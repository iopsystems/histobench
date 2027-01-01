//! Equivalent bucket outputs for current cumulative query APIs.
use crate::{Geometry, values};
use std::hint::black_box;

pub type BucketValue = (u64, u64, u64); // inclusive start, inclusive end, individual count
pub type Output = [Option<BucketValue>; 5];

#[derive(Clone, Copy, Debug)]
pub enum Api {
    Map,
    Scalar,
    Buffer,
}

#[derive(Clone)]
pub enum Snapshot {
    Wide(iop::CumulativeROHistogram),
    Narrow(iop::CumulativeROHistogram32),
}

impl Snapshot {
    pub fn new(width: usize, shape: &str) -> Self {
        let config = iop::Config::new(10, 30).unwrap();
        let (index, count) = if shape == "lognormal" {
            let mut h = iop::Histogram::new(10, 30).unwrap();
            for v in values(
                shape,
                4096,
                Geometry {
                    gp: 10,
                    max_power: 30,
                    sigfig: 3,
                },
                42,
            ) {
                h.increment(v).unwrap();
            }
            let c = iop::CumulativeROHistogram::from(&h);
            (c.index().to_vec(), c.count().to_vec())
        } else {
            let n = match shape {
                "empty" => 0,
                "occupied1" => 1,
                "occupied8" => 8,
                "occupied4096" => 4096,
                _ => panic!("unknown query shape"),
            };
            (
                (0..n)
                    .map(|i| (i * config.total_buckets() / n) as u32)
                    .collect(),
                (1..=n as u64).collect(),
            )
        };
        match width {
            64 => Self::Wide(iop::CumulativeROHistogram::from_parts(config, index, count).unwrap()),
            32 => Self::Narrow(
                iop::CumulativeROHistogram32::from_parts(
                    config,
                    index,
                    count.into_iter().map(|c| c.try_into().unwrap()).collect(),
                )
                .unwrap(),
            ),
            _ => panic!("counter width must be 32 or 64"),
        }
    }

    pub fn occupied(&self) -> usize {
        match self {
            Self::Wide(h) => h.index().len(),
            Self::Narrow(h) => h.index().len(),
        }
    }
    pub fn object_bytes(&self) -> usize {
        match self {
            Self::Wide(h) => std::mem::size_of_val(h),
            Self::Narrow(h) => std::mem::size_of_val(h),
        }
    }

    pub fn query(&self, api: Api, qs: &[f64], output: &mut Output) {
        assert!(qs.len() <= output.len());
        macro_rules! map {
            ($h:expr, $library:ident) => {{
                let result = $h.as_ref().quantiles(qs).unwrap();
                for (slot, &q) in output.iter_mut().zip(qs) {
                    *slot = result.as_ref().map(|r| {
                        let b = r.get(&$library::Quantile::new(q).unwrap()).unwrap();
                        (b.start(), b.end(), b.count())
                    });
                }
            }};
        }
        macro_rules! current {
            ($h:expr) => {
                match api {
                    Api::Map => map!($h, iop),
                    Api::Scalar => {
                        for (slot, &q) in output.iter_mut().zip(qs) {
                            *slot = $h
                                .as_ref()
                                .quantile_bucket(q)
                                .unwrap()
                                .map(|b| (b.start(), b.end(), b.count()));
                        }
                    }
                    Api::Buffer => {
                        let mut native: [Option<iop::Bucket>; 5] = std::array::from_fn(|_| None);
                        $h.as_ref().quantile_buckets_into(qs, &mut native).unwrap();
                        for (slot, b) in output.iter_mut().zip(native).take(qs.len()) {
                            *slot = b.map(|b| (b.start(), b.end(), b.count()));
                        }
                    }
                }
            };
        }
        match self {
            Self::Wide(h) => current!(h),
            Self::Narrow(h) => current!(h),
        }
        black_box(&output[..qs.len()]);
    }
}

pub fn requests() -> Vec<[f64; 5]> {
    (0..256)
        .map(|i| [(i as f64 + 1.0) / 257.0, 0.99, 0.5, 0.9, 1.0])
        .collect()
}

pub fn request_index(cursor: usize, bank: usize) -> usize {
    (cursor + if bank == 1 { 0 } else { cursor / bank }) % 256
}

pub fn complete_iterations(estimated: usize, bank: usize) -> usize {
    let cycle = bank.max(256);
    estimated.clamp(1, 100000).div_ceil(cycle) * cycle
}

pub fn implementation(width: usize, api: Api) -> &'static str {
    match (width, api) {
        (64, Api::Map) => "cumulative64_map",
        (32, Api::Map) => "cumulative32_map",
        (64, Api::Scalar) => "cumulative64_scalar",
        (32, Api::Scalar) => "cumulative32_scalar",
        (64, Api::Buffer) => "cumulative64_buffer",
        (32, Api::Buffer) => "cumulative32_buffer",
        _ => panic!("unsupported counter width"),
    }
}
