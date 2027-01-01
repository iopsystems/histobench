//! Requested allocator bytes, including spare capacity. Not RSS or malloc metadata.
use crate::adapters::{OhFast, OhStandard, OtelMatched, Recorder, populated};
use ddsketch::canonical::mapping::IndexMapping;
use histogram_study::census::{CALLS, CURRENT, ENABLED, PEAK, REQUESTED, grow, shrink};
use histogram_study::{Geometry, dds, values};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hint::black_box,
    mem::size_of,
    sync::atomic::Ordering::Relaxed,
};

// Rust allocations go through this hook; OpenHistogram's C allocations reach
// the same counters through its allocator table (see `oh.rs`).
struct Meter;
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            grow(layout.size());
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            grow(layout.size());
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        shrink(layout.size());
        unsafe { System.dealloc(ptr, layout) };
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = unsafe { System.realloc(ptr, layout, size) };
        if !new.is_null() {
            shrink(layout.size());
            grow(size);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Meter = Meter;

fn measure<T>(build: impl FnOnce() -> T) -> (usize, usize, usize, usize) {
    histogram_study::census::reset();
    ENABLED.store(true, Relaxed);
    let x = black_box(build());
    let stats = (
        size_of::<T>(),
        CURRENT.load(Relaxed),
        PEAK.load(Relaxed),
        CALLS.load(Relaxed),
    );
    drop(x);
    let leftover = CURRENT.load(Relaxed);
    ENABLED.store(false, Relaxed);
    assert_eq!(
        leftover, 0,
        "measurement leaked or deallocated an external allocation"
    );
    stats
}

pub fn query_memory() {
    use histogram_study::query::{Api, Output, Snapshot, implementation, requests};
    println!(
        "implementation,shape,queries,occupied,object_bytes,retained_heap_bytes,output_bytes,native_buffer_bytes,query_retained_heap_bytes,query_peak_heap_bytes,query_requested_bytes,query_alloc_calls"
    );
    let requests = requests();
    for width in [64, 32] {
        for shape in [
            "empty",
            "occupied1",
            "occupied8",
            "occupied4096",
            "lognormal",
        ] {
            // Retain a constructed snapshot before metering query temporaries.
            let snapshot = Snapshot::new(width, shape);
            let retained = measure(|| snapshot.clone()).1;
            for api in [Api::Map, Api::Scalar, Api::Buffer] {
                for n in [1, 5] {
                    let stats = measure(|| {
                        let mut output: Output = [None; 5];
                        snapshot.query(api, &requests[0][..n], &mut output);
                        black_box(output)
                    });
                    let requested = REQUESTED.load(Relaxed);
                    assert_eq!(stats.1, 0, "query must not retain heap allocations");
                    if !matches!(api, Api::Map) {
                        assert_eq!((stats.2, stats.3, requested), (0, 0, 0));
                    } else if snapshot.occupied() > 0 {
                        assert!(stats.2 > 0 && stats.3 > 0 && requested > 0);
                    }
                    let native = if matches!(api, Api::Buffer) {
                        size_of::<[Option<iop::Bucket>; 5]>()
                    } else {
                        0
                    };
                    println!(
                        "{},{shape},{n},{},{},{retained},{},{native},{},{},{requested},{}",
                        implementation(width, api),
                        snapshot.occupied(),
                        snapshot.object_bytes(),
                        size_of::<Output>(),
                        stats.1,
                        stats.2,
                        stats.3
                    );
                }
            }
        }
    }
}

fn weighted_iop(g: Geometry, data: &[u64], count: u64) -> iop::Histogram {
    let mut h = iop::Histogram::new(g.gp, g.max_power).unwrap();
    for &v in data {
        h.add(v, count).unwrap();
    }
    h
}

// Keep the CSV schema fields explicit at measurement call sites.
#[allow(clippy::too_many_arguments)]
fn row(
    implementation: &str,
    g: Geometry,
    shape: &str,
    samples: u64,
    nnz: usize,
    count: u64,
    width: usize,
    logical: usize,
    stats: (usize, usize, usize, usize),
) {
    println!(
        "{implementation},{},{},{shape},{samples},{nnz},{count},{width},{},{},{},{},{logical}",
        g.gp, g.max_power, stats.0, stats.1, stats.2, stats.3
    );
}

// nnz is common input-grid occupancy; native DDS bins differ at matched alpha.
fn dds_rows(g: Geometry, shape: &str, data: &[u64], count: u64, nnz: usize, reported_count: u64) {
    let mapping =
        ddsketch::canonical::mapping::LogarithmicMapping::new(dds::relative_accuracy(g)).unwrap();
    let mut indices: Vec<_> = data
        .iter()
        .filter(|&&v| v > 0)
        .map(|&v| mapping.index(v as f64))
        .collect();
    indices.sort_unstable();
    indices.dedup();
    let span = if indices.is_empty() {
        0
    } else {
        (indices[indices.len() - 1] - indices[0] + 1) as usize
    };
    let samples = data.len() as u64 * count;
    row(
        "dds_dense",
        g,
        shape,
        samples,
        nnz,
        reported_count,
        8,
        span * 8,
        measure(|| {
            let mut h = dds::dense(g);
            for &v in data {
                h.add_n(v as f64, count);
            }
            assert_eq!(h.count(), samples);
            h
        }),
    );
    row(
        "dds_sparse",
        g,
        shape,
        samples,
        nnz,
        reported_count,
        8,
        indices.len() * 12,
        measure(|| {
            let mut h = dds::sparse(g);
            for &v in data {
                h.add_n(v as f64, count);
            }
            assert_eq!(h.count(), samples);
            h
        }),
    );
}

/// OpenHistogram and OTel rows. OTel recorder rows are the whole isolated
/// provider/meter/instrument/reader pipeline, not marginal per-series cost;
/// export rows are the snapshot alone with the producer still alive. OTel
/// counters are always u64 and it has no weighted record call, so its
/// occupancy rows use one observation per bucket only.
fn new_candidate_rows(
    g: Geometry,
    shape: &str,
    data: &[u64],
    count: u64,
    nnz: usize,
    reported_count: u64,
) {
    let samples = data.len() as u64 * count;
    if g.admits_openhistogram() {
        for (name, fast) in [("openhistogram", false), ("openhistogram_fast", true)] {
            let build = || {
                let mut h = if fast {
                    OhFast::new(g).0
                } else {
                    OhStandard::new(g).0
                };
                for &v in data {
                    h.add(v, count);
                }
                assert_eq!(h.total(), samples);
                h
            };
            let buckets = build().buckets();
            row(
                name,
                g,
                shape,
                samples,
                nnz,
                reported_count,
                8,
                buckets * 10,
                measure(build),
            );
        }
    }
    if count != 1 {
        return;
    }
    for name in ["otel_matched"] {
        let build = || {
            let h = OtelMatched::new(g).0;
            for &v in data {
                h.record(v);
            }
            h
        };
        let span = histogram_study::otel::point(&build().snapshot())
            .map_or(0, |p| p.positive_bucket().counts().count());
        row(
            name,
            g,
            shape,
            samples,
            nnz,
            reported_count,
            8,
            span * 8,
            measure(build),
        );
        let producer = build();
        row(
            &format!("{name}_export"),
            g,
            shape,
            samples,
            nnz,
            reported_count,
            8,
            span * 8,
            measure(|| producer.snapshot()),
        );
    }
}

pub fn run() {
    // Initialize process-global SDK state outside every measurement.
    drop(black_box(
        OtelMatched::new(Geometry::PROFILES[0]).0.snapshot(),
    ));
    println!(
        "implementation,gp,max_power,shape,samples,nnz,count_per_bucket,counter_width,object_bytes,retained_heap_bytes,peak_heap_bytes,alloc_calls,logical_payload_bytes"
    );
    for g in Geometry::PROFILES {
        let gp = g.gp;
        let geometry = iop::Histogram::new(gp, 30).unwrap();
        let all: Vec<_> = geometry.iter().map(|b| b.start()).collect();
        let mut occupancies = vec![0, 1, 10, 100, 1000, all.len()];
        if all.len() > 10000 {
            occupancies.push(10000);
        }
        occupancies.sort_unstable();
        occupancies.dedup();
        for nnz in occupancies {
            let selected: Vec<_> = (0..nnz).map(|i| all[i * all.len() / nnz]).collect();
            for count in [1u64, 255, 256, 65535, 65536, 1u64 << 32] {
                dds_rows(g, "occupancy", &selected, count, nnz, count);
                new_candidate_rows(g, "occupancy", &selected, count, nnz, count);
                let samples = nnz as u64 * count;
                let width = if count <= 255 {
                    1
                } else if count <= 65535 {
                    2
                } else if count <= u32::MAX as u64 {
                    4
                } else {
                    8
                };
                row(
                    "iop_dense64",
                    g,
                    "occupancy",
                    samples,
                    nnz,
                    count,
                    8,
                    all.len() * 8,
                    measure(|| weighted_iop(g, &selected, count)),
                );
                row(
                    "hdr_release",
                    g,
                    "occupancy",
                    samples,
                    nnz,
                    count,
                    8,
                    all.len() * 8,
                    measure(|| {
                        let mut h = <hdr::Histogram<u64> as Recorder>::new(g);
                        for &v in &selected {
                            h.record_n(v, count).unwrap();
                        }
                        h
                    }),
                );
                row(
                    "hdr_packed",
                    g,
                    "occupancy",
                    samples,
                    nnz,
                    count,
                    if nnz == 0 { 1 } else { width },
                    nnz * (4 + width),
                    measure(|| {
                        let mut h = <hdr_pr::packed::PackedHistogram as Recorder>::new(g);
                        for &v in &selected {
                            h.record_n(v, count).unwrap();
                        }
                        h
                    }),
                );
                row(
                    "iop_sparse64",
                    g,
                    "occupancy",
                    samples,
                    nnz,
                    count,
                    8,
                    nnz * 12,
                    measure(|| iop::SparseHistogram::from(&weighted_iop(g, &selected, count))),
                );
                row(
                    "iop_cumulative64",
                    g,
                    "occupancy",
                    samples,
                    nnz,
                    count,
                    8,
                    nnz * 12,
                    measure(|| {
                        iop::CumulativeROHistogram::from(&weighted_iop(g, &selected, count))
                    }),
                );
                if count <= u32::MAX as u64 {
                    row(
                        "iop_dense32",
                        g,
                        "occupancy",
                        samples,
                        nnz,
                        count,
                        4,
                        all.len() * 4,
                        measure(|| {
                            let mut h = iop::Histogram32::new(gp, 30).unwrap();
                            for &v in &selected {
                                h.add(v, count as u32).unwrap();
                            }
                            h
                        }),
                    );
                }
                if samples <= u32::MAX as u64 {
                    row(
                        "iop_cumulative32",
                        g,
                        "occupancy",
                        samples,
                        nnz,
                        count,
                        4,
                        nnz * 8,
                        measure(|| {
                            iop::CumulativeROHistogram32::try_from(&weighted_iop(
                                g, &selected, count,
                            ))
                            .unwrap()
                        }),
                    );
                }
            }
        }
        for shape in ["constant", "lognormal", "log_uniform"] {
            let data = values(shape, 4096, g, 42);
            let h = populated::<iop::Histogram>(g, &data);
            let nnz = h.as_slice().iter().filter(|&&v| v != 0).count();
            let max_count = *h.as_slice().iter().max().unwrap();
            dds_rows(g, shape, &data, 1, nnz, max_count);
            new_candidate_rows(g, shape, &data, 1, nnz, max_count);
            let packed = populated::<hdr_pr::packed::PackedHistogram>(g, &data);
            let width = packed.count_width() as usize;
            row(
                "iop_dense64",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                8,
                all.len() * 8,
                measure(|| populated::<iop::Histogram>(g, &data)),
            );
            row(
                "iop_dense32",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                4,
                all.len() * 4,
                measure(|| populated::<iop::Histogram32>(g, &data)),
            );
            row(
                "hdr_release",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                8,
                all.len() * 8,
                measure(|| populated::<hdr::Histogram<u64>>(g, &data)),
            );
            row(
                "hdr_pr_dense",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                8,
                all.len() * 8,
                measure(|| populated::<hdr_pr::Histogram<u64>>(g, &data)),
            );
            row(
                "hdr_packed",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                width,
                nnz * (4 + width),
                measure(|| populated::<hdr_pr::packed::PackedHistogram>(g, &data)),
            );
            row(
                "iop_sparse64",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                8,
                nnz * 12,
                measure(|| iop::SparseHistogram::from(&populated::<iop::Histogram>(g, &data))),
            );
            row(
                "iop_cumulative64",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                8,
                nnz * 12,
                measure(|| {
                    iop::CumulativeROHistogram::from(&populated::<iop::Histogram>(g, &data))
                }),
            );
            row(
                "iop_cumulative32",
                g,
                shape,
                data.len() as u64,
                nnz,
                max_count,
                4,
                nnz * 8,
                measure(|| {
                    iop::CumulativeROHistogram32::try_from(&populated::<iop::Histogram>(g, &data))
                        .unwrap()
                }),
            );
        }
    }
}
