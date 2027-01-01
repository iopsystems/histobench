#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub gp: u8,
    pub max_power: u8,
    pub sigfig: u8,
}

impl Geometry {
    pub fn high(self) -> u64 {
        (1u64 << self.max_power) - 1
    }
    /// The three precision profiles every comparator suite runs. The first,
    /// gp4 / HDR 1 significant digit / DDS α = 1/16 / OTel scale 4, is the
    /// coarse 10% ceiling under which OpenHistogram's fixed decimal geometry
    /// (about 10% at best) is eligible; gp7 and gp10 are the original two.
    pub const PROFILES: [Geometry; 3] = [
        Geometry {
            gp: 4,
            max_power: 30,
            sigfig: 1,
        },
        Geometry {
            gp: 7,
            max_power: 30,
            sigfig: 2,
        },
        Geometry {
            gp: 10,
            max_power: 30,
            sigfig: 3,
        },
    ];
    /// OpenHistogram's precision is fixed, so it joins only the coarse profile.
    pub fn admits_openhistogram(self) -> bool {
        self.gp == 4
    }
}

/// SplitMix64: the stream is independent of rand crate versions.
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    pub fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / ((1u64 << 53) as f64)
    }
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.next_u64() as usize % (i + 1);
            items.swap(i, j);
        }
    }
}

/// Synthetic microsecond-valued observations, not a claimed production trace.
pub fn values(shape: &str, n: usize, g: Geometry, seed: u64) -> Vec<u64> {
    let mut rng = Rng(seed);
    let mut out: Vec<_> = (0..n)
        .map(|_| {
            let v = match shape {
                "constant" => 1000.0,
                "narrow" => 950.0 + 100.0 * rng.unit(),
                "lognormal" => {
                    let z = (-2.0 * rng.unit().ln()).sqrt()
                        * (std::f64::consts::TAU * rng.unit()).cos();
                    (1000.0f64.ln() + 1.5 * z).exp()
                }
                "bimodal" => {
                    if rng.unit() < 0.99 {
                        800.0 + 400.0 * rng.unit()
                    } else {
                        100000.0 + 100000.0 * rng.unit()
                    }
                }
                "log_uniform" | "ascending" | "descending" => {
                    2.0f64.powf(rng.unit() * g.max_power as f64)
                }
                _ => panic!("unknown shape: {shape}"),
            };
            (v as u64).clamp(1, g.high())
        })
        .collect();
    if shape == "ascending" {
        out.sort_unstable();
    }
    if shape == "descending" {
        out.sort_unstable_by(|a, b| b.cmp(a));
    }
    out
}

pub fn exact_quantile(values: &[u64], q: f64) -> u64 {
    assert!(!values.is_empty() && (0.0..=1.0).contains(&q));
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let rank = ((q * sorted.len() as f64).ceil() as usize).max(1);
    sorted[rank - 1]
}

pub const QUANTILES: [f64; 5] = [0.5, 0.9, 0.99, 0.999, 1.0];

/// Consume the public API result; allocations and metadata are part of its cost.
pub fn iop_query(h: &impl iop::SampleQuantiles, qs: &[f64]) -> u64 {
    match h.quantiles(std::hint::black_box(qs)).unwrap() {
        Some(result) => result
            .entries()
            .values()
            .fold(0u64, |a, b| a.wrapping_add(b.end())),
        None => 0,
    }
}
pub mod census;
pub mod dds;
pub mod oh;
pub mod otel;
pub mod query;
