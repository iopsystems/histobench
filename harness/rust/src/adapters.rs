use histogram_study::{Geometry, iop_query};

pub trait Query {
    fn query(&self, qs: &[f64]) -> u64;
}
pub trait Recorder: Query + Sized {
    fn new(g: Geometry) -> Self;
    fn record(&mut self, v: u64);
    fn total(&self) -> u64;
}

macro_rules! iop_query_impl {
    ($($t:ty),*) => { $(impl Query for $t {
        fn query(&self, qs: &[f64]) -> u64 { iop_query(self, qs) }
    })* };
}
iop_query_impl!(
    iop::Histogram,
    iop::Histogram32,
    iop::SparseHistogram,
    iop::SparseHistogram32,
    iop::CumulativeROHistogram,
    iop::CumulativeROHistogram32
);
macro_rules! iop_recorder {
    ($t:ty) => {
        impl Recorder for $t {
            fn new(g: Geometry) -> Self {
                Self::new(g.gp, g.max_power).unwrap()
            }
            fn record(&mut self, v: u64) {
                self.increment(v).unwrap();
            }
            fn total(&self) -> u64 {
                self.as_slice().iter().map(|&v| v as u64).sum()
            }
        }
    };
}
iop_recorder!(iop::Histogram);
iop_recorder!(iop::Histogram32);

macro_rules! hdr_recorder {
    ($t:ty) => {
        impl Query for $t {
            fn query(&self, qs: &[f64]) -> u64 {
                qs.iter()
                    .map(|&q| self.value_at_quantile(std::hint::black_box(q)))
                    .fold(0, u64::wrapping_add)
            }
        }
        impl Recorder for $t {
            fn new(g: Geometry) -> Self {
                Self::new_with_bounds(1, g.high(), g.sigfig).unwrap()
            }
            fn record(&mut self, v: u64) {
                self.record(v).unwrap();
            }
            fn total(&self) -> u64 {
                self.len()
            }
        }
    };
}
hdr_recorder!(hdr::Histogram<u64>);
hdr_recorder!(hdr_pr::Histogram<u64>);
hdr_recorder!(hdr_pr::packed::PackedHistogram);

/// The same dense HDR histogram queried through the batch API added in 7.6.0:
/// one pass over the counts answers every requested quantile. The per-call
/// contract above stays as the comparable baseline; this is the fairest
/// five-quantile report HDR can give.
#[derive(Clone)]
pub struct Batch<T>(pub T);
macro_rules! hdr_batch {
    ($t:ty) => {
        impl Query for Batch<$t> {
            fn query(&self, qs: &[f64]) -> u64 {
                self.0
                    .value_at_quantiles(qs.iter().copied().map(std::hint::black_box))
                    .fold(0, u64::wrapping_add)
            }
        }
    };
}
hdr_batch!(hdr::Histogram<u64>);
hdr_batch!(hdr_pr::Histogram<u64>);

impl<S: ddsketch::canonical::store::Store> Query
    for ddsketch::canonical::DDSketch<ddsketch::canonical::mapping::LogarithmicMapping, S>
{
    fn query(&self, qs: &[f64]) -> u64 {
        qs.iter()
            .map(|&q| {
                self.quantile(std::hint::black_box(q))
                    .map(f64::to_bits)
                    .unwrap_or(0)
            })
            .fold(0, u64::wrapping_add)
    }
}
impl<S: ddsketch::canonical::store::Store + Default> Recorder
    for ddsketch::canonical::DDSketch<ddsketch::canonical::mapping::LogarithmicMapping, S>
{
    fn new(g: Geometry) -> Self {
        histogram_study::dds::new(g)
    }
    fn record(&mut self, v: u64) {
        self.add(v as f64);
    }
    fn total(&self) -> u64 {
        self.count()
    }
}

pub fn populated<R: Recorder>(g: Geometry, data: &[u64]) -> R {
    let mut h = R::new(g);
    for &v in data {
        h.record(v);
    }
    h
}

// ---------------------------------------------------------------- OpenHistogram
// Canonical libcircllhist. Its decimal log-linear geometry is fixed (90 bins
// per decade, about 10% worst-case relative error), so it is only built for
// the coarse precision profile; `new` rejects the finer ones.
macro_rules! openhistogram {
    ($name:ident, $fast:expr) => {
        #[derive(Clone)]
        pub struct $name(pub histogram_study::oh::OpenHistogram);
        impl Query for $name {
            fn query(&self, qs: &[f64]) -> u64 {
                let mut out = [0.0f64; 8];
                let out = &mut out[..qs.len()];
                self.0.query_into(std::hint::black_box(qs), out);
                out.iter().map(|v| v.to_bits()).fold(0, u64::wrapping_add)
            }
        }
        impl Recorder for $name {
            fn new(g: Geometry) -> Self {
                assert!(
                    g.admits_openhistogram(),
                    "OpenHistogram cannot meet gp{} precision",
                    g.gp
                );
                Self(histogram_study::oh::OpenHistogram::new($fast))
            }
            fn record(&mut self, v: u64) {
                self.0.add(v, 1);
            }
            fn total(&self) -> u64 {
                self.0.total()
            }
        }
    };
}
openhistogram!(OhStandard, false);
openhistogram!(OhFast, true);

// ---------------------------------------------------------------- OpenTelemetry
// The public Rust SDK pipeline. A recorder's in-place "query" is the complete
// consumer report: a cumulative collection into a fresh export followed by
// five nearest-rank reads of it, because the SDK has no native quantile API.
// `OtelExport` is the already-exported snapshot, whose query is the reads alone.
macro_rules! otel {
    ($name:ident, $ctor:expr) => {
        #[derive(Clone)]
        pub struct $name(pub std::sync::Arc<histogram_study::otel::Otel>);
        impl Query for $name {
            fn query(&self, qs: &[f64]) -> u64 {
                let snapshot = self.0.snapshot();
                histogram_study::otel::query(&snapshot, qs)
            }
        }
        impl Recorder for $name {
            fn new(g: Geometry) -> Self {
                Self(std::sync::Arc::new(($ctor)(g)))
            }
            fn record(&mut self, v: u64) {
                self.0.record(v);
            }
            fn total(&self) -> u64 {
                self.0.total()
            }
        }
    };
}
otel!(OtelMatched, |g: Geometry| {
    histogram_study::otel::Otel::matched(g.gp, g.max_power)
});
otel!(OtelAdaptive, |_g: Geometry| {
    histogram_study::otel::Otel::adaptive160()
});

#[derive(Clone)]
pub struct OtelExport(pub std::sync::Arc<histogram_study::otel::Snapshot>);
impl Query for OtelExport {
    fn query(&self, qs: &[f64]) -> u64 {
        histogram_study::otel::query(&self.0, qs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use histogram_study::{QUANTILES, values};

    fn coarse() -> Geometry {
        Geometry::PROFILES[0]
    }

    #[test]
    fn openhistogram_records_queries_merges_clones_and_clears() {
        let g = coarse();
        let data = values("lognormal", 4096, g, 42);
        for fast in [false, true] {
            let mut h = histogram_study::oh::OpenHistogram::new(fast);
            for &v in &data {
                h.add(v, 1);
            }
            assert_eq!(h.total(), 4096);
            let q = h.quantiles(&QUANTILES);
            assert!(q.windows(2).all(|w| w[0] <= w[1]), "{q:?}");
            let copy = h.clone();
            assert_eq!(copy.total(), 4096);
            assert_eq!(copy.quantiles(&QUANTILES), q);
            h.merge(&copy);
            assert_eq!(h.total(), 8192);
            assert_eq!(copy.total(), 4096, "merge must not consume its source");
            assert!(h.mean() > 0.0);
            h.clear();
            assert_eq!(h.total(), 0);
        }
        let a = populated::<OhStandard>(g, &data);
        let b = populated::<OhFast>(g, &data);
        assert_eq!(
            a.query(&QUANTILES),
            b.query(&QUANTILES),
            "fast index changes lookup, not results"
        );
    }

    #[test]
    #[should_panic(expected = "cannot meet gp7")]
    fn openhistogram_refuses_finer_profiles() {
        let _ = OhStandard::new(Geometry::PROFILES[1]);
    }

    /// Why adaptive OTel is rejected: one configuration whose scale, and so its
    /// error bound, is chosen by the data rather than by the precision profile.
    #[test]
    fn adaptive_otel_bound_follows_the_data_not_the_configuration() {
        let scale = |g: Geometry, shape: &str| {
            let h = populated::<OtelAdaptive>(g, &values(shape, 4096, g, 42)).0;
            histogram_study::otel::point(&h.snapshot()).unwrap().scale()
        };
        let coarse = Geometry::PROFILES[0];
        for g in Geometry::PROFILES {
            assert!(scale(g, "constant") > scale(g, "log_uniform"));
            assert_eq!(scale(g, "log_uniform"), scale(coarse, "log_uniform"));
        }
    }

    /// Why matched OTel is admitted: its scale, and so its bound, holds from the
    /// smallest to the largest value of the configured range.
    #[test]
    fn matched_otel_keeps_its_scale_across_the_configured_range() {
        for g in Geometry::PROFILES {
            let h = populated::<OtelMatched>(g, &values("log_uniform", 4096, g, 42)).0;
            h.record(1);
            h.record((1u64 << g.max_power) - 1);
            let s = h.snapshot();
            assert_eq!(
                histogram_study::otel::point(&s).unwrap().scale(),
                g.gp as i8
            );
        }
    }

    #[test]
    fn otel_recorder_export_and_reads_agree() {
        for g in Geometry::PROFILES {
            let data = values("lognormal", 4096, g, 42);
            for adaptive in [false, true] {
                let h = if adaptive {
                    populated::<OtelAdaptive>(g, &data).0
                } else {
                    populated::<OtelMatched>(g, &data).0
                };
                assert_eq!(h.total(), 4096);
                let s = h.snapshot();
                let p = histogram_study::otel::point(&s).unwrap();
                if !adaptive {
                    assert_eq!(p.scale(), g.gp as i8);
                } else {
                    assert!(p.positive_bucket().counts().count() <= 160);
                }
                // In-place report (collect + reads) equals reads of an export.
                let inplace = if adaptive {
                    OtelAdaptive(h.clone()).query(&QUANTILES)
                } else {
                    OtelMatched(h.clone()).query(&QUANTILES)
                };
                let export = OtelExport(std::sync::Arc::new(h.snapshot()));
                assert_eq!(inplace, export.query(&QUANTILES));
                let mean = histogram_study::otel::mean(&s);
                let exact = data.iter().sum::<u64>() as f64 / data.len() as f64;
                assert!(
                    (mean - exact).abs() < 1e-9 * exact,
                    "SDK keeps the exact sum"
                );
            }
        }
    }

    #[test]
    fn otel_series_bank_keeps_every_series() {
        use histogram_study::otel::{KeyValue, Otel};
        let h = Otel::matched(7, 30);
        let attrs: Vec<[KeyValue; 1]> = (0..64)
            .map(|i| [KeyValue::new("series", i as i64)])
            .collect();
        for i in 0..6400u64 {
            h.record_with(1 + i % 1000, &attrs[(i % 64) as usize]);
        }
        assert_eq!(h.total_all(), 6400);
    }
}
