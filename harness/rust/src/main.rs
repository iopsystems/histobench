mod adapters;
mod audit;
mod concurrency;
#[cfg(feature = "memory")]
mod memory;

use adapters::{Batch, OhFast, OhStandard, OtelExport, OtelMatched, Query, Recorder, populated};
use histogram_study::{Geometry, QUANTILES, Rng, dds, values};
use std::{
    hint::black_box,
    io::{self, Write},
    time::Instant,
};

struct Case {
    operation: String,
    implementation: &'static str,
    shape: String,
    g: Geometry,
    samples: usize,
    bank: usize,
    reports: usize,
    units: usize,
    unit: &'static str,
    run: Box<dyn FnMut(usize) -> u128>,
    iterations: usize,
}

fn timed(n: usize, mut work: impl FnMut()) -> u128 {
    let start = Instant::now();
    for _ in 0..n {
        work();
    }
    start.elapsed().as_nanos()
}

fn add_record<R: Recorder + 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    shape: &str,
    g: Geometry,
    data: &[u64],
) {
    for existing in [false, true] {
        let data = data.to_vec();
        let units = data.len();
        cases.push(Case {
            operation: if existing {
                "record_existing"
            } else {
                "record_fresh"
            }
            .into(),
            implementation: name,
            shape: shape.into(),
            g,
            samples: units,
            bank: 1,
            reports: 0,
            units,
            unit: "ns/record",
            iterations: 1,
            run: Box::new(move |n| {
                let mut elapsed = 0;
                for _ in 0..n {
                    let mut h = if existing {
                        populated::<R>(g, &data)
                    } else {
                        R::new(g)
                    };
                    let start = Instant::now();
                    for &v in black_box(&data) {
                        h.record(black_box(v));
                    }
                    black_box(&h);
                    elapsed += start.elapsed().as_nanos();
                    assert_eq!(
                        h.total(),
                        (data.len() * if existing { 2 } else { 1 }) as u64
                    );
                }
                elapsed
            }),
        });
    }
}

fn add_query<Q: Query + Clone + 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    shape: &str,
    g: Geometry,
    samples: usize,
    h: Q,
) {
    add_query_owned(cases, name, shape, g, samples, h.clone(), vec![0.99]);
    add_query_owned(cases, name, shape, g, samples, h, QUANTILES.to_vec());
}
fn add_query_owned<Q: Query + 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    shape: &str,
    g: Geometry,
    samples: usize,
    h: Q,
    qs: Vec<f64>,
) {
    cases.push(Case {
        operation: format!("query{}", qs.len()),
        implementation: name,
        shape: shape.into(),
        g,
        samples,
        bank: 1,
        reports: 1,
        units: 1,
        unit: "ns/report",
        iterations: 1,
        run: Box::new(move |n| {
            timed(n, || {
                black_box(h.query(black_box(&qs)));
            })
        }),
    });
}

fn add_window<R: Recorder + 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    shape: &str,
    g: Geometry,
    data: &[u64],
    reports: usize,
) {
    let data = data.to_vec();
    cases.push(Case {
        operation: "fresh_window".into(),
        implementation: name,
        shape: shape.into(),
        g,
        samples: data.len(),
        bank: 1,
        reports,
        units: 1,
        unit: "ns/window",
        iterations: 1,
        run: Box::new(move |n| {
            timed(n, || {
                let h = populated::<R>(g, black_box(&data));
                for _ in 0..reports {
                    black_box(h.query(black_box(&QUANTILES)));
                }
                black_box(&h);
                drop(h);
            })
        }),
    });
}

fn add_bank<R: Recorder + 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    g: Geometry,
    bank: usize,
    routing: &'static str,
) {
    let data = values("lognormal", 32768, g, 77);
    let mut rng = Rng(99);
    let route: Vec<usize> = (0..data.len())
        .map(|_| {
            let x = rng.next_u64();
            if routing == "hot90" && !x.is_multiple_of(10) {
                0
            } else {
                (x / 10) as usize % bank
            }
        })
        .collect();
    cases.push(Case {
        operation: "bank_record".into(),
        implementation: name,
        shape: routing.into(),
        g,
        samples: data.len(),
        bank,
        reports: 0,
        units: data.len(),
        unit: "ns/record",
        iterations: 1,
        run: Box::new(move |n| {
            let mut elapsed = 0;
            for _ in 0..n {
                let mut hs: Vec<R> = (0..bank).map(|_| R::new(g)).collect();
                // One prior pass fixes the initial occupancy; every timed pass has the same state.
                for (&v, &idx) in data.iter().zip(&route) {
                    hs[idx].record(v);
                }
                let start = Instant::now();
                for (&v, &idx) in black_box(&data).iter().zip(black_box(&route)) {
                    hs[idx].record(black_box(v));
                }
                black_box(&hs);
                elapsed += start.elapsed().as_nanos();
                assert_eq!(
                    hs.iter().map(Recorder::total).sum::<u64>(),
                    2 * data.len() as u64
                );
            }
            elapsed
        }),
    });
}

fn operation_cases(full: bool) -> Vec<Case> {
    let mut cases = Vec::new();
    let shapes: &[&str] = if full {
        &[
            "constant",
            "narrow",
            "lognormal",
            "bimodal",
            "log_uniform",
            "ascending",
            "descending",
        ]
    } else {
        &["constant", "lognormal", "log_uniform"]
    };
    for g in Geometry::PROFILES {
        let oh = g.admits_openhistogram();
        for &shape in shapes {
            let data = values(shape, 4096, g, 42);
            add_new_candidates(&mut cases, shape, g, &data);
            add_record::<iop::Histogram>(&mut cases, "iop_dense64", shape, g, &data);
            add_record::<iop::Histogram32>(&mut cases, "iop_dense32", shape, g, &data);
            add_record::<hdr::Histogram<u64>>(&mut cases, "hdr_release", shape, g, &data);
            add_record::<hdr_pr::Histogram<u64>>(&mut cases, "hdr_pr_dense", shape, g, &data);
            add_record::<hdr_pr::packed::PackedHistogram>(
                &mut cases,
                "hdr_packed",
                shape,
                g,
                &data,
            );
            add_record::<dds::Dense>(&mut cases, "dds_dense", shape, g, &data);
            add_record::<dds::Sparse>(&mut cases, "dds_sparse", shape, g, &data);
            add_query(
                &mut cases,
                "dds_dense",
                shape,
                g,
                data.len(),
                populated::<dds::Dense>(g, &data),
            );
            add_query(
                &mut cases,
                "dds_sparse",
                shape,
                g,
                data.len(),
                populated::<dds::Sparse>(g, &data),
            );
            add_dds_merge::<ddsketch::canonical::store::DenseStore>(
                &mut cases,
                "dds_dense",
                shape,
                g,
                &data,
            );
            add_dds_merge::<ddsketch::canonical::store::SparseStore>(
                &mut cases,
                "dds_sparse",
                shape,
                g,
                &data,
            );
            let h = populated::<iop::Histogram>(g, &data);
            add_analytics(&mut cases, shape, g, &data);
            add_query(&mut cases, "iop_dense64", shape, g, data.len(), h.clone());
            add_query(
                &mut cases,
                "iop_dense32",
                shape,
                g,
                data.len(),
                populated::<iop::Histogram32>(g, &data),
            );
            add_query(
                &mut cases,
                "hdr_release",
                shape,
                g,
                data.len(),
                populated::<hdr::Histogram<u64>>(g, &data),
            );
            add_query(
                &mut cases,
                "hdr_pr_dense",
                shape,
                g,
                data.len(),
                populated::<hdr_pr::Histogram<u64>>(g, &data),
            );
            add_query(
                &mut cases,
                "hdr_release_batch",
                shape,
                g,
                data.len(),
                Batch(populated::<hdr::Histogram<u64>>(g, &data)),
            );
            add_query(
                &mut cases,
                "hdr_pr_batch",
                shape,
                g,
                data.len(),
                Batch(populated::<hdr_pr::Histogram<u64>>(g, &data)),
            );
            for qs in [vec![0.99], QUANTILES.to_vec()] {
                add_query_owned(
                    &mut cases,
                    "hdr_packed",
                    shape,
                    g,
                    data.len(),
                    populated::<hdr_pr::packed::PackedHistogram>(g, &data),
                    qs,
                );
            }
            add_query(
                &mut cases,
                "iop_sparse64",
                shape,
                g,
                data.len(),
                iop::SparseHistogram::from(&h),
            );
            add_query(
                &mut cases,
                "iop_cumulative64",
                shape,
                g,
                data.len(),
                iop::CumulativeROHistogram::from(&h),
            );
            add_query(
                &mut cases,
                "iop_cumulative32",
                shape,
                g,
                data.len(),
                iop::CumulativeROHistogram32::try_from(&h).unwrap(),
            );
            for conversion in ["iop_sparse64", "iop_cumulative64", "iop_cumulative32"] {
                let source = h.clone();
                cases.push(Case {
                    operation: "snapshot_build".into(),
                    implementation: conversion,
                    shape: shape.into(),
                    g,
                    samples: data.len(),
                    bank: 1,
                    reports: 0,
                    units: 1,
                    unit: "ns/snapshot",
                    iterations: 1,
                    run: Box::new(move |n| {
                        timed(n, || match conversion {
                            "iop_sparse64" => {
                                black_box(iop::SparseHistogram::from(black_box(&source)));
                            }
                            "iop_cumulative64" => {
                                black_box(iop::CumulativeROHistogram::from(black_box(&source)));
                            }
                            _ => {
                                black_box(
                                    iop::CumulativeROHistogram32::try_from(black_box(&source))
                                        .unwrap(),
                                );
                            }
                        })
                    }),
                });
            }
            for reports in [1, 10, 100] {
                add_window::<dds::Dense>(&mut cases, "dds_dense", shape, g, &data, reports);
                add_window::<dds::Sparse>(&mut cases, "dds_sparse", shape, g, &data, reports);
                add_window::<iop::Histogram>(&mut cases, "iop_dense64", shape, g, &data, reports);
                add_window::<hdr::Histogram<u64>>(
                    &mut cases,
                    "hdr_release",
                    shape,
                    g,
                    &data,
                    reports,
                );
                add_window::<hdr_pr::packed::PackedHistogram>(
                    &mut cases,
                    "hdr_packed",
                    shape,
                    g,
                    &data,
                    reports,
                );
                for conversion in ["iop_sparse64", "iop_cumulative64", "iop_cumulative32"] {
                    let data = data.clone();
                    cases.push(Case {
                        operation: "fresh_window".into(),
                        implementation: conversion,
                        shape: shape.into(),
                        g,
                        samples: data.len(),
                        bank: 1,
                        reports,
                        units: 1,
                        unit: "ns/window",
                        iterations: 1,
                        run: Box::new(move |n| {
                            timed(n, || {
                                let source = populated::<iop::Histogram>(g, black_box(&data));
                                macro_rules! report {
                                    ($h:expr) => {{
                                        let snapshot = $h;
                                        drop(source);
                                        for _ in 0..reports {
                                            black_box(snapshot.query(black_box(&QUANTILES)));
                                        }
                                        drop(snapshot);
                                    }};
                                }
                                match conversion {
                                    "iop_sparse64" => report!(iop::SparseHistogram::from(&source)),
                                    "iop_cumulative64" => {
                                        report!(iop::CumulativeROHistogram::from(&source))
                                    }
                                    _ => report!(
                                        iop::CumulativeROHistogram32::try_from(&source).unwrap()
                                    ),
                                }
                            })
                        }),
                    });
                }
            }
        }
        for bank in [1, 64, 1024] {
            for route in ["uniform", "hot90"] {
                add_bank::<OtelMatched>(&mut cases, "otel_matched", g, bank, route);
                add_bank_otel(&mut cases, "otel_matched_series", g, bank, route);
                if oh {
                    add_bank::<OhStandard>(&mut cases, "openhistogram", g, bank, route);
                    add_bank::<OhFast>(&mut cases, "openhistogram_fast", g, bank, route);
                }
                add_bank::<dds::Dense>(&mut cases, "dds_dense", g, bank, route);
                add_bank::<dds::Sparse>(&mut cases, "dds_sparse", g, bank, route);
                add_bank::<iop::Histogram>(&mut cases, "iop_dense64", g, bank, route);
                add_bank::<iop::Histogram32>(&mut cases, "iop_dense32", g, bank, route);
                add_bank::<hdr::Histogram<u64>>(&mut cases, "hdr_release", g, bank, route);
                add_bank::<hdr_pr::packed::PackedHistogram>(
                    &mut cases,
                    "hdr_packed",
                    g,
                    bank,
                    route,
                );
            }
        }
    }
    add_query_api_cases(&mut cases);
    cases
}

fn add_query_api_cases(cases: &mut Vec<Case>) {
    use histogram_study::query::{Api, Snapshot, implementation, requests};
    use std::rc::Rc;
    for width in [64, 32] {
        for shape in [
            "empty",
            "occupied1",
            "occupied8",
            "occupied4096",
            "lognormal",
        ] {
            for bank_size in [1, 2048] {
                if shape == "empty" && bank_size != 1 {
                    continue;
                }

                let seed = Snapshot::new(width, shape);
                let bank = Rc::new((0..bank_size).map(|_| seed.clone()).collect::<Vec<_>>());
                for api in [Api::Map, Api::Scalar, Api::Buffer] {
                    for count in [1, 5] {
                        let bank = bank.clone();
                        let requests = requests();
                        let mut output = [None; 5];
                        cases.push(Case {
                            operation: format!("query_buckets{count}"),
                            implementation: implementation(width, api),
                            shape: shape.into(),
                            g: Geometry {
                                gp: 10,
                                max_power: 30,
                                sigfig: 3,
                            },
                            samples: if shape == "lognormal" {
                                4096
                            } else {
                                seed.occupied()
                            },
                            bank: bank_size,
                            reports: 1,
                            units: 1,
                            unit: "ns/report",
                            iterations: 1,
                            run: Box::new(move |n| {
                                // Each block starts at the same route/request sequence.
                                let mut cursor = 0usize;
                                timed(n, || {
                                    let h = black_box(&bank[cursor % bank.len()]);
                                    let qs = black_box(
                                        &requests[histogram_study::query::request_index(
                                            cursor,
                                            bank.len(),
                                        )][..count],
                                    );
                                    cursor = cursor.wrapping_add(1);
                                    h.query(api, qs, &mut output);
                                    black_box(&output[..count]);
                                })
                            }),
                        });
                    }
                }
            }
        }
    }
}

// Native comparisons share the exact retained inputs between merge-only and
// merge-plus-report cases. Every measured operation constructs and drops a fresh
// destination. Validation is deliberately outside the timing closure.
fn add_native_merge<R: 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    shape: &str,
    g: Geometry,
    samples: usize,
    sources: Vec<R>,
    new: impl Fn(Geometry) -> R + Copy + 'static,
    merge: impl Fn(&mut R, &R) + Copy + 'static,
    sum: Option<fn(&[&R]) -> R>,
    total: impl Fn(&R) -> u64,
    report: impl Fn(&R) -> u64 + Copy + 'static,
) {
    assert_eq!(sources.len(), 8);
    assert_eq!(sources.iter().map(&total).sum::<u64>(), samples as u64);
    let mut check = new(g);
    for source in &sources {
        merge(&mut check, source);
    }
    if let Some(sum) = sum {
        let summed = sum(&sources.iter().collect::<Vec<_>>());
        assert_eq!(total(&summed), total(&check));
        assert_eq!(report(&summed), report(&check));
    }
    assert_eq!(total(&check), samples as u64);
    drop(check);
    let sources = std::rc::Rc::new(sources);
    for reports in [0, 1] {
        let sources = std::rc::Rc::clone(&sources);
        cases.push(Case {
            operation: if reports == 0 {
                "analytics_merge8"
            } else {
                "analytics_merge8_report"
            }
            .into(),
            implementation: name,
            shape: shape.into(),
            g,
            samples,
            bank: 1,
            reports,
            units: 1,
            unit: "ns/operation",
            iterations: 1,
            run: Box::new(move |n| {
                let refs: Vec<_> = sources.iter().collect();
                timed(n, || {
                    let merged = if let Some(sum) = sum {
                        sum(black_box(&refs))
                    } else {
                        let mut result = new(g);
                        for source in sources.iter() {
                            merge(&mut result, black_box(source));
                        }
                        result
                    };
                    black_box(&merged);
                    if reports != 0 {
                        black_box(report(&merged));
                    }
                })
            }),
        });
    }
}

fn add_dds_merge<S: ddsketch::canonical::store::Store + Default + 'static>(
    cases: &mut Vec<Case>,
    name: &'static str,
    shape: &str,
    g: Geometry,
    data: &[u64],
) {
    type Sketch<S> =
        ddsketch::canonical::DDSketch<ddsketch::canonical::mapping::LogarithmicMapping, S>;
    let sources = data
        .chunks(512)
        .map(|part| populated::<Sketch<S>>(g, part))
        .collect();
    add_native_merge(
        cases,
        name,
        shape,
        g,
        data.len(),
        sources,
        dds::new::<S>,
        |dst, src| dst.merge(src),
        None,
        |h| h.count(),
        |h| h.query(black_box(&QUANTILES)),
    );
}

fn add_analytics(cases: &mut Vec<Case>, shape: &str, g: Geometry, data: &[u64]) {
    let dense: Vec<_> = data
        .chunks(512)
        .map(|part| populated::<iop::Histogram>(g, part))
        .collect();
    let dense32 = data
        .chunks(512)
        .map(|part| populated::<iop::Histogram32>(g, part))
        .collect();
    let sparse = dense.iter().map(iop::SparseHistogram::from).collect();
    let hdrs = data
        .chunks(512)
        .map(|part| populated::<hdr::Histogram<u64>>(g, part))
        .collect();
    add_native_merge(
        cases,
        "iop_dense64",
        shape,
        g,
        data.len(),
        dense,
        <iop::Histogram as Recorder>::new,
        |dst, src| dst.checked_add_assign(src).unwrap(),
        Some(|sources| iop::Histogram::checked_sum(sources).unwrap()),
        Recorder::total,
        |h| h.query(black_box(&QUANTILES)),
    );
    add_native_merge(
        cases,
        "iop_dense32",
        shape,
        g,
        data.len(),
        dense32,
        <iop::Histogram32 as Recorder>::new,
        |dst, src| dst.checked_add_assign(src).unwrap(),
        Some(|sources| iop::Histogram32::checked_sum(sources).unwrap()),
        Recorder::total,
        |h| h.query(black_box(&QUANTILES)),
    );
    add_native_merge(
        cases,
        "iop_sparse64",
        shape,
        g,
        data.len(),
        sparse,
        |g| iop::SparseHistogram::new(g.gp, g.max_power).unwrap(),
        |dst, src| *dst = dst.checked_add(src).unwrap(),
        None,
        |h| h.iter().map(|bucket| bucket.count()).sum(),
        |h| iop::CumulativeROHistogram::from(h).query(black_box(&QUANTILES)),
    );
    add_native_merge(
        cases,
        "hdr_release",
        shape,
        g,
        data.len(),
        hdrs,
        <hdr::Histogram<u64> as Recorder>::new,
        |dst, src| dst.add(src).unwrap(),
        None,
        Recorder::total,
        |h| h.query(black_box(&QUANTILES)),
    );
    let common = |operation: &str, implementation, run: Box<dyn FnMut(usize) -> u128>| Case {
        operation: operation.into(),
        implementation,
        shape: shape.into(),
        g,
        samples: data.len(),
        bank: 1,
        reports: 1,
        units: 1,
        unit: "ns/operation",
        iterations: 1,
        run,
    };
    let h = populated::<iop::Histogram>(g, data);
    let cumulative = iop::CumulativeROHistogram::from(&h);
    cases.push(common(
        "analytics_mean",
        "iop_cumulative64",
        Box::new(move |n| {
            timed(n, || {
                black_box(black_box(&cumulative).mean());
            })
        }),
    ));
    let hdr = populated::<hdr::Histogram<u64>>(g, data);
    cases.push(common(
        "analytics_mean",
        "hdr_release",
        Box::new(move |n| {
            timed(n, || {
                black_box(black_box(&hdr).mean());
            })
        }),
    ));
    if g.gp == 10 {
        cases.push(common(
            "analytics_downsample_gp7",
            "iop_dense64",
            Box::new(move |n| {
                timed(n, || {
                    black_box(black_box(&h).downsample(7).unwrap());
                })
            }),
        ));
    }
}

/// Every evaluation the original candidates receive, for OTel (matched scale)
/// and, at the coarse profile it can meet, OpenHistogram (standard and fast
/// index). The adaptive OTel setting has no configured error bound, so it is
/// audited for accuracy (`audit.rs`) but never timed. OTel has no native quantile API or offline merge: its
/// in-place report is collect + five reads, its offline read is the five reads
/// of an export, and its export is timed as its snapshot build.
fn add_new_candidates(cases: &mut Vec<Case>, shape: &str, g: Geometry, data: &[u64]) {
    add_record::<OtelMatched>(cases, "otel_matched", shape, g, data);
    add_query(
        cases,
        "otel_matched",
        shape,
        g,
        data.len(),
        populated::<OtelMatched>(g, data),
    );
    for (name, recorder) in [("otel_matched_export", populated::<OtelMatched>(g, data).0)] {
        add_query(
            cases,
            name,
            shape,
            g,
            data.len(),
            OtelExport(std::sync::Arc::new(recorder.snapshot())),
        );
        let snapshot = recorder.snapshot();
        assert_eq!(histogram_study::otel::count(&snapshot), data.len() as u64);
        cases.push(Case {
            operation: "analytics_mean".into(),
            implementation: name,
            shape: shape.into(),
            g,
            samples: data.len(),
            bank: 1,
            reports: 1,
            units: 1,
            unit: "ns/operation",
            iterations: 1,
            run: Box::new(move |n| {
                timed(n, || {
                    black_box(histogram_study::otel::mean(black_box(&snapshot)));
                })
            }),
        });
        cases.push(Case {
            operation: "snapshot_build".into(),
            implementation: name,
            shape: shape.into(),
            g,
            samples: data.len(),
            bank: 1,
            reports: 0,
            units: 1,
            unit: "ns/snapshot",
            iterations: 1,
            run: Box::new(move |n| {
                timed(n, || {
                    black_box(black_box(&recorder).snapshot());
                })
            }),
        });
    }
    for reports in [1, 10, 100] {
        add_window::<OtelMatched>(cases, "otel_matched", shape, g, data, reports);
    }
    if !g.admits_openhistogram() {
        return;
    }
    add_record::<OhStandard>(cases, "openhistogram", shape, g, data);
    add_record::<OhFast>(cases, "openhistogram_fast", shape, g, data);
    add_query(
        cases,
        "openhistogram",
        shape,
        g,
        data.len(),
        populated::<OhStandard>(g, data),
    );
    add_query(
        cases,
        "openhistogram_fast",
        shape,
        g,
        data.len(),
        populated::<OhFast>(g, data),
    );
    for reports in [1, 10, 100] {
        add_window::<OhStandard>(cases, "openhistogram", shape, g, data, reports);
        add_window::<OhFast>(cases, "openhistogram_fast", shape, g, data, reports);
    }
    for (name, fast) in [("openhistogram", false), ("openhistogram_fast", true)] {
        let sources: Vec<_> = data
            .chunks(512)
            .map(|part| {
                let mut h = histogram_study::oh::OpenHistogram::new(fast);
                for &v in part {
                    h.add(v, 1);
                }
                h
            })
            .collect();
        add_native_merge(
            cases,
            name,
            shape,
            g,
            data.len(),
            sources,
            move |_| histogram_study::oh::OpenHistogram::new(fast),
            |dst, src| dst.merge(src),
            None,
            |h| h.total(),
            |h| {
                let mut out = [0.0; 5];
                h.query_into(black_box(&QUANTILES), &mut out);
                out.iter().map(|v| v.to_bits()).fold(0, u64::wrapping_add)
            },
        );
        let mut h = histogram_study::oh::OpenHistogram::new(fast);
        for &v in data {
            h.add(v, 1);
        }
        cases.push(Case {
            operation: "analytics_mean".into(),
            implementation: name,
            shape: shape.into(),
            g,
            samples: data.len(),
            bank: 1,
            reports: 1,
            units: 1,
            unit: "ns/operation",
            iterations: 1,
            run: Box::new(move |n| {
                timed(n, || {
                    black_box(black_box(&h).mean());
                })
            }),
        });
    }
}

/// OTel's own way to hold many histograms: one instrument whose series are
/// distinguished by an attribute, so every record also resolves its attribute
/// set. Routing and the prior pass match `add_bank`.
fn add_bank_otel(
    cases: &mut Vec<Case>,
    name: &'static str,
    g: Geometry,
    bank: usize,
    routing: &'static str,
) {
    use histogram_study::otel::{KeyValue, Otel};
    let data = values("lognormal", 32768, g, 77);
    let mut rng = Rng(99);
    let route: Vec<usize> = (0..data.len())
        .map(|_| {
            let x = rng.next_u64();
            if routing == "hot90" && !x.is_multiple_of(10) {
                0
            } else {
                (x / 10) as usize % bank
            }
        })
        .collect();
    let attrs: Vec<[KeyValue; 1]> = (0..bank)
        .map(|i| [KeyValue::new("series", i as i64)])
        .collect();
    cases.push(Case {
        operation: "bank_record".into(),
        implementation: name,
        shape: routing.into(),
        g,
        samples: data.len(),
        bank,
        reports: 0,
        units: data.len(),
        unit: "ns/record",
        iterations: 1,
        run: Box::new(move |n| {
            let mut elapsed = 0;
            for _ in 0..n {
                let h = Otel::matched(g.gp, g.max_power);
                for (&v, &idx) in data.iter().zip(&route) {
                    h.record_with(v, &attrs[idx]);
                }
                let start = Instant::now();
                for (&v, &idx) in black_box(&data).iter().zip(black_box(&route)) {
                    h.record_with(black_box(v), &attrs[idx]);
                }
                black_box(&h);
                elapsed += start.elapsed().as_nanos();
                assert_eq!(h.total_all(), 2 * data.len() as u64);
            }
            elapsed
        }),
    });
}

fn operations(full: bool, rounds: usize, target_ms: f64) {
    let mut cases = operation_cases(full);
    eprintln!("Calibrating {} cases", cases.len());
    for c in &mut cases {
        let estimate = (c.run)(1).max(1);
        // Cap setup-heavy bank cases; aggregate timer spans, never subtract overhead.
        let cap = if c.operation == "bank_record" {
            64
        } else {
            100000
        };
        c.iterations = ((target_ms * 1e6 / estimate as f64).ceil() as usize).clamp(1, cap);
        if c.operation.starts_with("query_buckets") {
            c.iterations = histogram_study::query::complete_iterations(c.iterations, c.bank);
        }
        (c.run)(c.iterations.min(4));
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "round,operation,implementation,shape,gp,max_power,samples,bank,reports,iterations,units,elapsed_ns,ns_per_unit,unit").unwrap();
    for round in 0..rounds {
        let mut order: Vec<_> = (0..cases.len()).collect();
        Rng(900 + round as u64).shuffle(&mut order);
        for idx in order {
            let c = &mut cases[idx];
            let elapsed = (c.run)(c.iterations);
            let cost = elapsed as f64 / (c.iterations * c.units) as f64;
            writeln!(
                out,
                "{round},{},{},{},{},{},{},{},{},{},{},{elapsed},{cost:.6},{}",
                c.operation,
                c.implementation,
                c.shape,
                c.g.gp,
                c.g.max_power,
                c.samples,
                c.bank,
                c.reports,
                c.iterations,
                c.units,
                c.unit
            )
            .unwrap();
        }
        out.flush().unwrap();
        eprintln!("operations block {}/{}", round + 1, rounds);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("operations");
    let full = args.iter().any(|s| s == "--full");
    let rounds = std::env::var("STUDY_ROUNDS")
        .ok()
        .map(|s| s.parse().unwrap())
        .unwrap_or(if full { 21 } else { 7 });
    let ms = std::env::var("STUDY_MS")
        .ok()
        .map(|s| s.parse().unwrap())
        .unwrap_or(if full { 25.0 } else { 3.0 });
    match mode {
        "accuracy" => dds::audit(),
        "audit" => audit::run(),
        "operations" => operations(full, rounds, ms),
        "concurrency" => concurrency::run(full, rounds),
        #[cfg(feature = "memory")]
        "memory" => memory::run(),
        #[cfg(feature = "memory")]
        "query-memory" => memory::query_memory(),
        _ => panic!("mode must be operations, concurrency, or memory (feature required)"),
    }
}
