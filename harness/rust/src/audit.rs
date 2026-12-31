//! Accuracy audit for every timed candidate at every precision profile, plus
//! adaptive OTel, which is audited but not timed: its precision follows the
//! data span, so no configuration bounds its error and the study rejects it.
//! Each candidate's native estimate is compared with the exact value at its
//! own rank convention (DDS: round_ties_even(q·(N−1)); everyone else nearest
//! rank) and checked against its error budget: 2^-gp for the fixed-geometry
//! designs, 10% for OpenHistogram (coarse profile only), and the realized
//! 2^(2^-scale)−1 for adaptive OTel.
use crate::adapters::{OhFast, OhStandard, OtelAdaptive, OtelMatched, populated};
use histogram_study::{Geometry, dds, exact_quantile, values};

pub const SHAPES: [&str; 8] = [
    "constant",
    "lognormal",
    "log_uniform",
    "ascending",
    "descending",
    "boundary",
    "wide_tail",
    "wide_tail_descending",
];
pub const QS: [f64; 6] = [0.0, 0.5, 0.9, 0.99, 0.999, 1.0];

pub fn fixture(shape: &str, g: Geometry) -> Vec<u64> {
    match shape {
        "boundary" => {
            let mut d = vec![0, 1, 9, 10, 11, 99, 100, 101, 999, 1000, 1001, g.high()];
            for p in 1..g.max_power as u32 {
                d.extend([(1 << p) - 1, 1 << p, (1 << p) + 1]);
            }
            d
        }
        "wide_tail" | "wide_tail_descending" => {
            let mut d = vec![1; 4096];
            d[4095] = g.high();
            if shape.ends_with("descending") {
                d.reverse();
            }
            d
        }
        _ => values(shape, 4096, g, 42),
    }
}

pub fn candidates(g: Geometry) -> Vec<&'static str> {
    let mut names = vec![
        "iop_dense64",
        "iop_dense32",
        "hdr_release",
        "hdr_pr_dense",
        "hdr_packed",
        "dds_dense",
        "dds_sparse",
        "otel_matched",
        "otel_adaptive",
    ];
    if g.admits_openhistogram() {
        names.extend(["openhistogram", "openhistogram_fast"]);
    }
    names
}

pub struct Row {
    pub name: &'static str,
    pub shape: &'static str,
    pub gp: u8,
    pub q: f64,
    pub exact_nearest: f64,
    pub exact_native: f64,
    pub estimate: f64,
    pub error_nearest: f64,
    pub error_native: f64,
    pub budget: f64,
    pub within: bool,
    pub scale: Option<i8>,
    pub samples: usize,
}

fn h2(h: &impl iop::SampleQuantiles, q: f64) -> f64 {
    let r = h.quantile(q).unwrap().unwrap();
    let b = r.entries().values().next().unwrap();
    if q == 0.0 {
        b.start() as f64
    } else {
        b.end() as f64
    }
}

/// Estimates at `QS` plus the OTel scale when applicable.
fn estimates(name: &str, g: Geometry, data: &[u64]) -> (Vec<f64>, Option<i8>) {
    let hdr = |v: &dyn Fn(f64) -> u64| QS.iter().map(|&q| v(q) as f64).collect::<Vec<_>>();
    match name {
        "iop_dense64" => {
            let h = populated::<iop::Histogram>(g, data);
            (QS.iter().map(|&q| h2(&h, q)).collect(), None)
        }
        "iop_dense32" => {
            let h = populated::<iop::Histogram32>(g, data);
            (QS.iter().map(|&q| h2(&h, q)).collect(), None)
        }
        "hdr_release" => {
            let h = populated::<hdr::Histogram<u64>>(g, data);
            (hdr(&|q| h.value_at_quantile(q)), None)
        }
        "hdr_pr_dense" => {
            let h = populated::<hdr_pr::Histogram<u64>>(g, data);
            (hdr(&|q| h.value_at_quantile(q)), None)
        }
        "hdr_packed" => {
            let h = populated::<hdr_pr::packed::PackedHistogram>(g, data);
            (hdr(&|q| h.value_at_quantile(q)), None)
        }
        "dds_dense" => {
            let h = populated::<dds::Dense>(g, data);
            (QS.iter().map(|&q| h.quantile(q).unwrap()).collect(), None)
        }
        "dds_sparse" => {
            let h = populated::<dds::Sparse>(g, data);
            (QS.iter().map(|&q| h.quantile(q).unwrap()).collect(), None)
        }
        "openhistogram" => (populated::<OhStandard>(g, data).0.quantiles(&QS), None),
        "openhistogram_fast" => (populated::<OhFast>(g, data).0.quantiles(&QS), None),
        "otel_matched" | "otel_adaptive" => {
            let h = if name == "otel_matched" {
                populated::<OtelMatched>(g, data).0
            } else {
                populated::<OtelAdaptive>(g, data).0
            };
            let s = h.snapshot();
            let p = histogram_study::otel::point(&s).unwrap();
            let scale = p.scale();
            if name == "otel_matched" {
                assert_eq!(scale, g.gp as i8, "matched OTel downscaled");
            }
            (
                QS.iter()
                    .map(|&q| histogram_study::otel::quantile(&s, q).unwrap())
                    .collect(),
                Some(scale),
            )
        }
        _ => panic!("unknown candidate {name}"),
    }
}

pub fn rows() -> Vec<Row> {
    let mut out = Vec::new();
    for g in Geometry::PROFILES {
        for shape in SHAPES {
            let data = fixture(shape, g);
            let mut sorted = data.clone();
            sorted.sort_unstable();
            for name in candidates(g) {
                let (est, scale) = estimates(name, g, &data);
                for (&q, estimate) in QS.iter().zip(est) {
                    let exact = exact_quantile(&data, q) as f64;
                    let native = if name.starts_with("dds") {
                        sorted[(q * (sorted.len() - 1) as f64).round_ties_even() as usize] as f64
                    } else {
                        exact
                    };
                    let error = |x: f64| {
                        if x == 0.0 {
                            estimate.abs()
                        } else {
                            (estimate - x).abs() / x
                        }
                    };
                    let budget = match name {
                        "otel_adaptive" => 2f64.powf(2f64.powi(-(scale.unwrap() as i32))) - 1.0,
                        "openhistogram" | "openhistogram_fast" => 0.1,
                        _ => 2f64.powi(-(g.gp as i32)),
                    };
                    out.push(Row {
                        name,
                        shape,
                        gp: g.gp,
                        q,
                        exact_nearest: exact,
                        exact_native: native,
                        estimate,
                        error_nearest: error(exact),
                        error_native: error(native),
                        budget,
                        within: error(native) <= budget + 1e-12,
                        scale,
                        samples: data.len(),
                    });
                }
            }
        }
    }
    out
}

pub fn run() {
    println!(
        "implementation,gp,shape,samples,quantile,exact_nearest,exact_native,estimate,relative_error_nearest,relative_error_native,budget,within_native_bound,otel_scale"
    );
    for r in rows() {
        println!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{}",
            r.name,
            r.gp,
            r.shape,
            r.samples,
            r.q,
            r.exact_nearest,
            r.exact_native,
            r.estimate,
            r.error_nearest,
            r.error_native,
            r.budget,
            r.within,
            r.scale.map(|s| s.to_string()).unwrap_or_default()
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_candidate_meets_its_budget_at_every_profile() {
        let rows = super::rows();
        let failures: Vec<_> = rows
            .iter()
            .filter(|r| !r.within)
            .map(|r| {
                format!(
                    "{} gp{} {} q={} est={} native={} budget={}",
                    r.name, r.gp, r.shape, r.q, r.estimate, r.exact_native, r.budget
                )
            })
            .collect();
        assert!(
            failures.is_empty(),
            "{} failures:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
