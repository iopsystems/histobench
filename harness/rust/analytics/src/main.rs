use histogram::{Config, CumulativeROHistogram, CumulativeROHistogram32, Histogram, Histogram32};
#[cfg(feature = "meter")]
use serde_json::json;
use std::{hint::black_box, time::Instant};

#[cfg(feature = "meter")]
mod meter;

trait Snapshot: Clone + PartialEq + std::fmt::Debug {
    #[cfg(feature = "meter")]
    const WIDTH: &'static str;
    fn from_dense(source: &Histogram) -> Self;
    fn merge(&self, other: &Self) -> Self;
    fn downsample(&self) -> Self;
    fn dense_adapter(inputs: &[Self], gp: u8) -> Self;
    fn report(&self);
    fn total(&self) -> u64;
    fn occupied(&self) -> usize;
    #[cfg(feature = "meter")]
    fn consume_heap(self) -> usize;
}
macro_rules! snapshot {
    ($ty:ident, $dense:ident, $count:ty, $width:literal, $convert:expr) => {
        impl Snapshot for $ty {
            #[cfg(feature = "meter")]
            const WIDTH: &'static str = $width;
            fn from_dense(source: &Histogram) -> Self {
                ($convert)(source)
            }
            fn merge(&self, other: &Self) -> Self {
                self.checked_add(other).unwrap()
            }
            fn downsample(&self) -> Self {
                self.downsample(7).unwrap()
            }
            fn dense_adapter(inputs: &[Self], gp: u8) -> Self {
                let total: u128 = inputs.iter().map(|h| h.total_count() as u128).sum();
                assert!(total <= <$count>::MAX as u128);
                let mut out = $dense::new(gp, 30).unwrap();
                for input in inputs {
                    assert_eq!(input.config(), Config::new(10, 30).unwrap());
                    for bucket in input.iter() {
                        out.add(bucket.start(), bucket.count() as $count).unwrap();
                    }
                }
                Self::from(&out)
            }
            fn report(&self) {
                let mut output = std::array::from_fn::<_, 5, _>(|_| None);
                self.quantile_buckets_into(black_box(&[0.0, 0.5, 0.9, 0.99, 1.0]), &mut output)
                    .unwrap();
                black_box(output);
            }
            fn total(&self) -> u64 {
                self.total_count()
            }
            fn occupied(&self) -> usize {
                self.len()
            }
            #[cfg(feature = "meter")]
            fn consume_heap(self) -> usize {
                let (_, i, c) = self.into_parts();
                i.capacity() * 4 + c.capacity() * std::mem::size_of::<$count>()
            }
        }
    };
}
snapshot!(
    CumulativeROHistogram,
    Histogram,
    u64,
    "u64",
    CumulativeROHistogram::from
);
snapshot!(
    CumulativeROHistogram32,
    Histogram32,
    u32,
    "u32",
    |h: &Histogram| CumulativeROHistogram32::try_from(h).unwrap()
);

fn inputs<S: Snapshot>(shape: &str, windows: usize) -> Vec<S> {
    let occupied = if shape == "shared8" { 8 } else { 2048 };
    let mut output = Vec::with_capacity(windows);
    for window in 0..windows {
        let mut dense = Histogram::new(10, 30).unwrap();
        let len = dense.as_slice().len();
        for i in 0..occupied {
            let offset = if shape == "shifted2048" {
                window * 131
            } else {
                0
            };
            let idx = (i * len / occupied + offset) % len;
            dense.as_mut_slice()[idx] = ((window % 5 + 1) * (i % 7 + 1)) as u64;
        }
        output.push(S::from_dense(&dense));
    }
    output
}
fn balanced<S: Snapshot>(inputs: &[S]) -> S {
    match inputs.len() {
        1 => inputs[0].clone(),
        2 => inputs[0].merge(&inputs[1]),
        n => balanced(&inputs[..n / 2]).merge(&balanced(&inputs[n / 2..])),
    }
}
fn transform<S: Snapshot>(inputs: &[S], method: &str) -> S {
    match method {
        "left_fold" => {
            let mut output = inputs[0].merge(&inputs[1]);
            for input in &inputs[2..] {
                output = output.merge(input);
            }
            output
        }
        "balanced" => balanced(inputs),
        "dense_adapter" => S::dense_adapter(inputs, 10),
        "direct_downsample" => inputs[0].downsample(),
        "dense_downsample" => S::dense_adapter(&inputs[..1], 7),
        _ => panic!("unknown transform"),
    }
}
#[derive(Clone)]
struct Case {
    shape: &'static str,
    windows: usize,
    method: &'static str,
    reports: usize,
}
fn cases() -> Vec<Case> {
    let mut output = Vec::new();
    for shape in ["shared8", "shared2048", "shifted2048"] {
        for windows in [2, 8, 64] {
            for method in ["left_fold", "balanced", "dense_adapter"] {
                for reports in [0, 1, 100] {
                    output.push(Case {
                        shape,
                        windows,
                        method,
                        reports,
                    });
                }
            }
            for reports in [1, 100] {
                output.push(Case {
                    shape,
                    windows,
                    method: "query_only",
                    reports,
                });
            }
        }
        for method in ["direct_downsample", "dense_downsample"] {
            output.push(Case {
                shape,
                windows: 1,
                method,
                reports: 0,
            });
        }
    }
    output
}
struct Prepared<S> {
    case: Case,
    inputs: Vec<S>,
    summary: S,
}
impl<S: Snapshot> Prepared<S> {
    fn run(&self) {
        if self.case.method == "query_only" {
            for _ in 0..self.case.reports {
                black_box(&self.summary).report();
            }
        } else {
            let output = transform(black_box(&self.inputs), self.case.method);
            for _ in 0..self.case.reports {
                black_box(&output).report();
            }
            black_box(output);
        }
    }
}
fn prepare<S: Snapshot>() -> Vec<Prepared<S>> {
    cases()
        .into_iter()
        .map(|case| {
            let inputs = inputs::<S>(case.shape, case.windows);
            let summary = S::dense_adapter(&inputs, 10);
            if case.method != "query_only" {
                let expected = if case.windows == 1 {
                    S::dense_adapter(&inputs, 7)
                } else {
                    summary.clone()
                };
                assert_eq!(transform(&inputs, case.method), expected);
            }
            Prepared {
                case,
                inputs,
                summary,
            }
        })
        .collect()
}
fn elapsed<S: Snapshot>(case: &Prepared<S>, iterations: usize) -> u128 {
    let start = Instant::now();
    for _ in 0..iterations {
        case.run();
    }
    start.elapsed().as_nanos()
}
#[allow(clippy::assertions_on_constants)]
fn perf(rounds: usize) {
    assert!(
        !cfg!(feature = "meter"),
        "timing must use uninstrumented build"
    );
    let wide = prepare::<CumulativeROHistogram>();
    let narrow = prepare::<CumulativeROHistogram32>();
    let n = wide.len();
    let mut iterations = Vec::new();
    for i in 0..n * 2 {
        let probe = if i < n {
            elapsed(&wide[i], 8)
        } else {
            elapsed(&narrow[i - n], 8)
        };
        iterations.push((15_000_000u128 * 8 / probe.max(1)).clamp(1, 65536) as usize);
    }
    println!(
        "round,width,shape,windows,method,reports,iterations,elapsed_ns,ns_per_operation,output_occupied,total_count"
    );
    let mut order: Vec<_> = (0..n * 2).collect();
    let mut rng = 19u64;
    for round in 0..rounds {
        for i in (1..order.len()).rev() {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            order.swap(i, rng as usize % (i + 1));
        }
        for &i in &order {
            let (width, case, time, occupied, total) = if i < n {
                let p = &wide[i];
                let output = if p.case.windows == 1 {
                    Snapshot::downsample(&p.inputs[0])
                } else {
                    p.summary.clone()
                };
                (
                    "u64",
                    &p.case,
                    elapsed(p, iterations[i]),
                    output.occupied(),
                    output.total(),
                )
            } else {
                let p = &narrow[i - n];
                let output = if p.case.windows == 1 {
                    Snapshot::downsample(&p.inputs[0])
                } else {
                    p.summary.clone()
                };
                (
                    "u32",
                    &p.case,
                    elapsed(p, iterations[i]),
                    output.occupied(),
                    output.total(),
                )
            };
            println!(
                "{round},{width},{},{},{},{},{},{},{:.9},{occupied},{total}",
                case.shape,
                case.windows,
                case.method,
                case.reports,
                iterations[i],
                time,
                time as f64 / iterations[i] as f64
            );
        }
    }
}
#[cfg(feature = "meter")]
fn census<S: Snapshot>(shape: &str, windows: usize, method: &str) {
    meter::begin();
    let inputs = inputs::<S>(shape, windows);
    let before = meter::stats();
    meter::checkpoint();
    let output = transform(&inputs, method);
    let built = meter::stats();
    meter::checkpoint();
    for _ in 0..100 {
        output.report();
    }
    let queried = meter::stats();
    assert_eq!(queried[4], 0);
    let total = output.total();
    let occupied = output.occupied();
    let output_heap = output.consume_heap();
    assert_eq!(built[0] - before[0], output_heap);
    let input_objects = inputs.len() * std::mem::size_of::<S>();
    drop(inputs);
    meter::end();
    println!(
        "{}",
        json!({"width":S::WIDTH,"shape":shape,"windows":windows,"method":method,
        "input_requested":before[0],"input_usable":before[1],"input_objects":input_objects,
        "bank_object":std::mem::size_of::<Vec<S>>(),"output_object":std::mem::size_of::<S>(),
        "output_requested":output_heap,"output_usable":built[1]-before[1],
        "peak_requested":built[2],"peak_usable":built[3],"allocation_calls":built[4],
        "query_calls":queried[4],"output_occupied":occupied,"total_count":total})
    );
}
#[cfg(feature = "meter")]
fn positive_control() {
    meter::begin();
    let mut values = vec![black_box(1u64); 1000];
    let first = meter::stats();
    assert_eq!(first[0], 8000);
    assert_eq!(first[4], 1);
    values.push(2);
    values.truncate(10);
    values.shrink_to_fit();
    assert_eq!(meter::stats()[0], values.capacity() * 8);
    drop(values);
    meter::end();
    println!("allocator positive control passed");
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    match args[1].as_str() {
        "perf" => perf(args[2].parse().unwrap()),
        "check" => {
            prepare::<CumulativeROHistogram>();
            prepare::<CumulativeROHistogram32>();
            println!("all transform outputs match dense replay");
        }
        #[cfg(feature = "meter")]
        "meter-check" => positive_control(),
        #[cfg(feature = "meter")]
        "census" => {
            if args[2] == "u64" {
                census::<CumulativeROHistogram>(&args[3], args[4].parse().unwrap(), &args[5]);
            } else {
                census::<CumulativeROHistogram32>(&args[3], args[4].parse().unwrap(), &args[5]);
            }
        }
        _ => {
            panic!("expected perf ROUNDS, check, meter-check, or census WIDTH SHAPE WINDOWS METHOD")
        }
    }
}
