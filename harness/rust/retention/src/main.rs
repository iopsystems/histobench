use histogram::{
    CumulativeROHistogram, CumulativeROHistogram32, Histogram, SparseHistogram, SparseHistogram32,
};
use serde_json::json;
use std::{hint::black_box, time::Instant};

#[cfg(feature = "meter")]
mod meter {
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        ffi::c_void,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    };
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    compile_error!("usable allocation census requires Linux/glibc");
    unsafe extern "C" {
        fn malloc_usable_size(ptr: *mut c_void) -> usize;
    }
    pub struct Meter;
    static ENABLED: AtomicBool = AtomicBool::new(false);
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static USABLE: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);
    static USABLE_PEAK: AtomicUsize = AtomicUsize::new(0);
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    fn add(requested: usize, usable: usize) {
        PEAK.fetch_max(LIVE.fetch_add(requested, Relaxed) + requested, Relaxed);
        USABLE_PEAK.fetch_max(USABLE.fetch_add(usable, Relaxed) + usable, Relaxed);
        CALLS.fetch_add(1, Relaxed);
    }
    fn remove(requested: usize, usable: usize) {
        LIVE.fetch_sub(requested, Relaxed);
        USABLE.fetch_sub(usable, Relaxed);
    }
    unsafe impl GlobalAlloc for Meter {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc(layout) };
            if !ptr.is_null() && ENABLED.load(Relaxed) {
                add(layout.size(), unsafe { malloc_usable_size(ptr.cast()) });
            }
            ptr
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc_zeroed(layout) };
            if !ptr.is_null() && ENABLED.load(Relaxed) {
                add(layout.size(), unsafe { malloc_usable_size(ptr.cast()) });
            }
            ptr
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if ENABLED.load(Relaxed) {
                remove(layout.size(), unsafe { malloc_usable_size(ptr.cast()) });
            }
            unsafe { System.dealloc(ptr, layout) };
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            let enabled = ENABLED.load(Relaxed);
            let old_usable = if enabled {
                unsafe { malloc_usable_size(ptr.cast()) }
            } else {
                0
            };
            let new = unsafe { System.realloc(ptr, layout, size) };
            if enabled && !new.is_null() {
                // Allocator-internal old/new overlap is not observable here.
                remove(layout.size(), old_usable);
                add(size, unsafe { malloc_usable_size(new.cast()) });
            }
            new
        }
    }
    #[global_allocator]
    static ALLOCATOR: Meter = Meter;
    pub fn begin() {
        assert!(!ENABLED.load(Relaxed));
        LIVE.store(0, Relaxed);
        USABLE.store(0, Relaxed);
        checkpoint();
        ENABLED.store(true, Relaxed);
    }
    pub fn checkpoint() {
        PEAK.store(LIVE.load(Relaxed), Relaxed);
        USABLE_PEAK.store(USABLE.load(Relaxed), Relaxed);
        CALLS.store(0, Relaxed);
    }
    pub fn stats() -> [usize; 5] {
        [
            LIVE.load(Relaxed),
            USABLE.load(Relaxed),
            PEAK.load(Relaxed),
            USABLE_PEAK.load(Relaxed),
            CALLS.load(Relaxed),
        ]
    }
    pub fn end() {
        ENABLED.store(false, Relaxed);
        assert_eq!((LIVE.load(Relaxed), USABLE.load(Relaxed)), (0, 0));
    }
}

enum Snapshot {
    S64(SparseHistogram),
    S32(SparseHistogram32),
    C64(CumulativeROHistogram),
    C32(CumulativeROHistogram32),
}
impl Snapshot {
    fn build(kind: usize, source: &Histogram) -> Self {
        match kind {
            0 => Self::S64(SparseHistogram::from(source)),
            1 => Self::S32(SparseHistogram32::try_from(source).unwrap()),
            2 => Self::C64(CumulativeROHistogram::from(source)),
            3 => Self::C32(CumulativeROHistogram32::try_from(source).unwrap()),
            _ => unreachable!(),
        }
    }
    fn compact(&mut self) {
        match self {
            Self::S64(h) => h.shrink_to_fit(),
            Self::S32(h) => h.shrink_to_fit(),
            Self::C64(h) => h.shrink_to_fit(),
            Self::C32(h) => h.shrink_to_fit(),
        }
    }
    #[cfg(feature = "meter")]
    fn object_bytes(&self) -> usize {
        match self {
            Self::S64(h) => std::mem::size_of_val(h),
            Self::S32(h) => std::mem::size_of_val(h),
            Self::C64(h) => std::mem::size_of_val(h),
            Self::C32(h) => std::mem::size_of_val(h),
        }
    }
    #[cfg(feature = "meter")]
    fn capacities(self) -> [usize; 2] {
        // Explicit widths handle empty vectors with allocated capacity correctly.
        match self {
            Self::S64(h) => {
                let (_, i, c) = h.into_parts();
                [i.capacity() * 4, c.capacity() * 8]
            }
            Self::S32(h) => {
                let (_, i, c) = h.into_parts();
                [i.capacity() * 4, c.capacity() * 4]
            }
            Self::C64(h) => {
                let (_, i, c) = h.into_parts();
                [i.capacity() * 4, c.capacity() * 8]
            }
            Self::C32(h) => {
                let (_, i, c) = h.into_parts();
                [i.capacity() * 4, c.capacity() * 4]
            }
        }
    }
}
const NAMES: [&str; 4] = ["sparse64", "sparse32", "cumulative64", "cumulative32"];
fn source(occupied: usize) -> Histogram {
    let mut h = Histogram::new(10, 30).unwrap();
    let values: Vec<_> = h.iter().map(|b| b.start()).collect();
    for i in 0..occupied {
        h.increment(values[i * values.len() / occupied]).unwrap();
    }
    h
}

#[cfg(feature = "meter")]
fn census(kind: usize, occupied: usize, compact: bool) {
    let dense = source(occupied);
    meter::begin();
    let mut h = black_box(Snapshot::build(kind, &dense));
    let built = meter::stats();
    meter::checkpoint();
    if compact {
        h.compact();
    }
    black_box(&h);
    let retained = meter::stats();
    let object = h.object_bytes();
    let capacities = h.capacities();
    meter::end();
    assert_eq!(capacities.iter().sum::<usize>(), retained[0]);
    assert!(retained[0] <= retained[1]);
    println!(
        "{}",
        json!({"kind":NAMES[kind],"occupied":occupied,"compact":compact,"object_bytes":object,
        "index_capacity_bytes":capacities[0],"count_capacity_bytes":capacities[1],
        "built_requested":built[0],"built_usable":built[1],"build_peak_requested":built[2],"build_peak_usable":built[3],"build_alloc_calls":built[4],
        "retained_requested":retained[0],"retained_usable":retained[1],"compact_peak_requested":retained[2],"compact_peak_usable":retained[3],"compact_alloc_calls":retained[4]})
    );
}

fn rss_bytes() -> i64 {
    let status = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap();
    status
        .lines()
        .find(|line| line.starts_with("Rss:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<i64>()
        .unwrap()
        * 1024
}
fn rss(kind: usize, occupied: usize, mode: usize, bank: usize) {
    let dense = source(occupied);
    let mut snapshots = Vec::with_capacity(bank);
    black_box(rss_bytes()); // Warm up the measurement helper's own allocations.
    let before = rss_bytes();
    for _ in 0..bank {
        let mut h = black_box(Snapshot::build(kind, &dense));
        if mode == 1 {
            h.compact();
        }
        snapshots.push(h);
    }
    let after_build = rss_bytes();
    if mode == 2 {
        for h in &mut snapshots {
            h.compact();
        }
    }
    let after = rss_bytes();
    black_box(&snapshots);
    println!(
        "{}",
        json!({"kind":NAMES[kind],"occupied":occupied,"mode":(["retain","compact_each","compact_after_bank"][mode]),"bank":bank,
        "bank_slot_bytes":std::mem::size_of::<Snapshot>(),"source_payload_bytes":dense.as_slice().len()*8,"rss_before":before,"rss_after_build":after_build,"rss_retained":after,"rss_delta":after-before,"rss_compact_change":after-after_build})
    );
}

fn perf(rounds: usize) {
    struct Case {
        kind: usize,
        n: usize,
        mode: usize,
        iterations: usize,
    }
    let full = Histogram::new(10, 30).unwrap().as_slice().len();
    let occupancies = [0, 1, 10, 100, 1000, 2423, full];
    let sources: Vec<_> = occupancies.iter().map(|&n| source(n)).collect();
    fn run(case: &Case, source: &Histogram) -> u128 {
        if case.mode == 2 {
            let mut elapsed = 0;
            for _ in 0..case.iterations {
                let mut h = Snapshot::build(case.kind, black_box(source));
                let start = Instant::now();
                h.compact();
                black_box(&h);
                elapsed += start.elapsed().as_nanos();
                drop(h);
            }
            elapsed
        } else {
            let start = Instant::now();
            for _ in 0..case.iterations {
                let mut h = Snapshot::build(case.kind, black_box(source));
                if case.mode == 1 {
                    h.compact();
                }
                drop(black_box(h));
            }
            start.elapsed().as_nanos()
        }
    }
    let mut cases = Vec::new();
    for kind in 0..4 {
        for (n, source) in sources.iter().enumerate() {
            for mode in 0..3 {
                let mut case = Case {
                    kind,
                    n,
                    mode,
                    iterations: 1,
                };
                let estimate = run(&case, source).max(1);
                case.iterations = (10_000_000 / estimate).clamp(8, 4096) as usize;
                cases.push(case);
            }
        }
    }
    println!("round,kind,occupied,mode,iterations,elapsed_ns,ns_per_snapshot");
    for round in 0..rounds {
        let mut order: Vec<_> = (0..cases.len()).collect();
        let mut random = 12345 + round as u64;
        for i in (1..order.len()).rev() {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            order.swap(i, random as usize % (i + 1));
        }
        for i in order {
            let c = &cases[i];
            let elapsed = run(c, &sources[c.n]);
            println!(
                "{round},{},{},{},{},{elapsed},{}",
                NAMES[c.kind],
                occupancies[c.n],
                ["build", "build_compact", "compact_only"][c.mode],
                c.iterations,
                elapsed as f64 / c.iterations as f64
            );
        }
    }
}

// Keep runtime CLI rejection for timing/RSS modes in the instrumented executable.
#[allow(clippy::assertions_on_constants)]
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let number = |i: usize| args[i].parse::<usize>().unwrap();
    match args[1].as_str() {
        "geometry" => println!("{}", Histogram::new(10, 30).unwrap().as_slice().len()),
        #[cfg(feature = "meter")]
        "meter-check" => {
            for value in [0u64, 7] {
                meter::begin();
                let mut v = black_box(vec![value; 1000]);
                let first = meter::stats();
                assert_eq!(first[0], v.capacity() * 8);
                assert!(first[1] >= first[0] && first[4] > 0);
                v.push(3);
                let grown = meter::stats();
                assert_eq!(grown[0], v.capacity() * 8);
                assert!(grown[2] >= grown[0] && grown[4] > first[4]);
                v.truncate(3);
                v.shrink_to_fit();
                black_box(&v);
                assert_eq!(meter::stats()[0], v.capacity() * 8);
                drop(v);
                meter::end();
            }
            println!("allocator accounting verified");
        }
        "perf" => {
            assert!(!cfg!(feature = "meter"), "Never time an instrumented build");
            perf(number(2));
        }
        "rss" => {
            assert!(!cfg!(feature = "meter"));
            rss(number(2), number(3), number(4), number(5));
        }
        #[cfg(feature = "meter")]
        "census" => census(number(2), number(3), number(4) != 0),
        _ => panic!("perf ROUNDS | rss KIND OCCUPIED MODE BANK | census KIND OCCUPIED COMPACT"),
    }
}
