//! The public OpenTelemetry Rust SDK metrics pipeline, not a reimplementation
//! of its private exponential-histogram aggregator: one provider, one meter,
//! one `u64` histogram instrument with no attributes, a cumulative
//! `ManualReader`, and a view selecting `Base2ExponentialHistogram`.
use opentelemetry::{metrics::Histogram, metrics::MeterProvider};
use opentelemetry_sdk::{
    Resource,
    error::OTelSdkResult,
    metrics::{
        Aggregation, InstrumentKind, ManualReader, Pipeline, SdkMeterProvider, Stream, Temporality,
        data::{AggregatedMetrics, ExponentialHistogramDataPoint, MetricData, ResourceMetrics},
        reader::MetricReader,
    },
};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};

pub type Snapshot = ResourceMetrics;
pub use opentelemetry::KeyValue;

#[derive(Clone, Debug)]
struct Reader(Arc<ManualReader>);
impl MetricReader for Reader {
    fn register_pipeline(&self, p: Weak<Pipeline>) {
        self.0.register_pipeline(p);
    }
    fn collect(&self, out: &mut ResourceMetrics) -> OTelSdkResult {
        self.0.collect(out)
    }
    fn force_flush(&self) -> OTelSdkResult {
        self.0.force_flush()
    }
    fn shutdown_with_timeout(&self, t: Duration) -> OTelSdkResult {
        self.0.shutdown_with_timeout(t)
    }
    fn temporality(&self, k: InstrumentKind) -> Temporality {
        self.0.temporality(k)
    }
}

/// An isolated SDK pipeline. Recording goes through the public instrument,
/// which the SDK synchronizes internally, so `&self` suffices and the value
/// may be shared between writer threads.
pub struct Otel {
    instrument: Histogram<u64>,
    reader: Reader,
    _provider: SdkMeterProvider,
    pub scale: i8,
    pub max_size: u32,
}
impl Otel {
    /// `scale` is the exponential-histogram scale (bucket boundaries at
    /// 2^(2^-scale) ratios); `max_size` caps buckets before the SDK downscales.
    pub fn new(scale: i8, max_size: u32) -> Self {
        let reader = Reader(Arc::new(
            ManualReader::builder()
                .with_temporality(Temporality::Cumulative)
                .build(),
        ));
        let provider = SdkMeterProvider::builder()
            .with_resource(Resource::builder_empty().build())
            .with_reader(reader.clone())
            .with_view(move |_| {
                Some(
                    Stream::builder()
                        .with_aggregation(Aggregation::Base2ExponentialHistogram {
                            max_size,
                            max_scale: scale,
                            record_min_max: true,
                        })
                        .build()
                        .unwrap(),
                )
            })
            .build();
        let instrument = provider
            .meter("histogram-study")
            .u64_histogram("observations")
            .build();
        Self {
            instrument,
            reader,
            _provider: provider,
            scale,
            max_size,
        }
    }
    /// Matched to an h2histogram geometry: scale = grouping power, and enough
    /// buckets for 1..2^max_power without downscaling.
    pub fn matched(gp: u8, max_power: u8) -> Self {
        Self::new(gp as i8, (max_power as u32) * (1u32 << gp) + 2)
    }
    /// The SDK's recommended exponential settings: 160 buckets, scale at most
    /// 20, downscaling until the occupied span fits. Precision follows the data.
    pub fn adaptive160() -> Self {
        Self::new(20, 160)
    }
    #[inline]
    pub fn record(&self, v: u64) {
        self.instrument.record(v, &[]);
    }
    /// Record into the series identified by `attrs`: how one OTel instrument
    /// holds many histograms (one data point per attribute set).
    #[inline]
    pub fn record_with(&self, v: u64, attrs: &[KeyValue]) {
        self.instrument.record(v, attrs);
    }
    /// Count across every exported series of this instrument.
    pub fn total_all(&self) -> u64 {
        let out = self.snapshot();
        let Some(metric) = out.scope_metrics().next().and_then(|s| s.metrics().next()) else {
            return 0;
        };
        match metric.data() {
            AggregatedMetrics::U64(MetricData::ExponentialHistogram(h)) => {
                h.data_points().map(|p| p.count() as u64).sum()
            }
            _ => panic!("OTel view failed: expected u64 exponential histogram"),
        }
    }
    /// Cumulative collection into a fresh `ResourceMetrics`; this is the
    /// export step a consumer would receive. No serialization or I/O.
    pub fn snapshot(&self) -> Snapshot {
        let mut out = ResourceMetrics::default();
        self.reader.collect(&mut out).unwrap();
        out
    }
    pub fn total(&self) -> u64 {
        point(&self.snapshot()).map_or(0, |p| p.count() as u64)
    }
}
pub fn point(out: &Snapshot) -> Option<&ExponentialHistogramDataPoint<u64>> {
    let metric = out.scope_metrics().next()?.metrics().next()?;
    match metric.data() {
        AggregatedMetrics::U64(MetricData::ExponentialHistogram(h)) => h.data_points().next(),
        _ => panic!("OTel view failed: expected u64 exponential histogram"),
    }
}
pub fn count(out: &Snapshot) -> u64 {
    point(out).map_or(0, |p| p.count() as u64)
}
/// Mean from the exported sum and count; the SDK maintains both on record.
pub fn mean(out: &Snapshot) -> f64 {
    point(out).map_or(0.0, |p| {
        if p.count() == 0 {
            0.0
        } else {
            p.sum() as f64 / p.count() as f64
        }
    })
}

/// Study-only consumer adapter over an exported snapshot: nearest-rank
/// selection, the positive bucket's upper boundary as the representative,
/// zero stays zero. The SDK offers no native quantile API; this is the
/// smallest reasonable read a consumer would implement.
pub fn quantile(out: &Snapshot, q: f64) -> Option<f64> {
    debug_assert!((0.0..=1.0).contains(&q));
    let p = point(out)?;
    if p.count() == 0 {
        return None;
    }
    debug_assert_eq!(p.negative_bucket().counts().sum::<u64>(), 0);
    let rank = ((q * p.count() as f64).ceil() as u64).max(1);
    let mut count = p.zero_count();
    if rank <= count {
        return Some(0.0);
    }
    for (i, n) in p.positive_bucket().counts().enumerate() {
        count += n;
        if count >= rank {
            return Some(2f64.powf(
                (p.positive_bucket().offset() as f64 + i as f64 + 1.0)
                    * 2f64.powi(-(p.scale() as i32)),
            ));
        }
    }
    panic!("OTel bucket count does not resolve rank")
}
/// Five adapter reads folded into one word, mirroring the other candidates'
/// `Query` contract: the snapshot is already exported.
pub fn query(out: &Snapshot, qs: &[f64]) -> u64 {
    qs.iter()
        .map(|&q| {
            quantile(out, std::hint::black_box(q))
                .map(f64::to_bits)
                .unwrap_or(0)
        })
        .fold(0, u64::wrapping_add)
}
