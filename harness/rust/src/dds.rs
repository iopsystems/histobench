//! Unmodified Saluki canonical sketches. Alpha matches an error budget, not bin geometry.
use crate::{Geometry, values};
use ddsketch::canonical::{
    DDSketch,
    mapping::{IndexMapping, LogarithmicMapping},
    store::{DenseStore, SparseStore, Store},
};

pub type Dense = DDSketch<LogarithmicMapping, DenseStore>;
pub type Sparse = DDSketch<LogarithmicMapping, SparseStore>;

pub fn relative_accuracy(g: Geometry) -> f64 {
    2.0f64.powi(-(g.gp as i32))
}
pub fn new<S: Store + Default>(g: Geometry) -> DDSketch<LogarithmicMapping, S> {
    DDSketch::new(
        LogarithmicMapping::new(relative_accuracy(g)).unwrap(),
        S::default(),
        S::default(),
    )
}
pub fn dense(g: Geometry) -> Dense {
    new(g)
}
pub fn sparse(g: Geometry) -> Sparse {
    new(g)
}
pub fn collapsing(g: Geometry) -> DDSketch {
    DDSketch::with_relative_accuracy(relative_accuracy(g)).unwrap()
}

fn audit_rows<S: Store>(
    name: &str,
    shape: &str,
    g: Geometry,
    sorted: &[u64],
    h: &DDSketch<LogarithmicMapping, S>,
    bin_limit: usize,
    collapsed: bool,
) {
    assert_eq!(h.count(), sorted.len() as u64);
    let alpha = relative_accuracy(g);
    let span =
        h.mapping().index(*sorted.last().unwrap() as f64) - h.mapping().index(sorted[0] as f64) + 1;
    for q in [0.0, 0.5, 0.9, 0.99, 0.999, 1.0] {
        let native_rank = (q * (sorted.len() - 1) as f64).round_ties_even() as usize;
        let nearest_rank = ((q * sorted.len() as f64).ceil() as usize).max(1) - 1;
        let exact_native = sorted[native_rank];
        let exact_nearest = sorted[nearest_rank];
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.quantile(q)));
        let panicked = outcome.is_err();
        let Some(estimate) = outcome.ok().flatten() else {
            assert!(bin_limit > 0, "missing quantile in headline candidate");
            println!(
                "{name},{shape},{},{alpha},{},{q},{native_rank},{nearest_rank},{exact_native},{exact_nearest},,,,false,{span},{bin_limit},{collapsed},{panicked}",
                g.gp,
                sorted.len()
            );
            continue;
        };
        let native_error = (estimate - exact_native as f64).abs() / exact_native as f64;
        let nearest_error = (estimate - exact_nearest as f64).abs() / exact_nearest as f64;
        let within = native_error <= alpha * (1.0 + 1e-9);
        if bin_limit == 0 {
            assert!(
                within,
                "native relative-error violation: {name}/{shape}/gp{} q{q}",
                g.gp
            );
        }
        println!(
            "{name},{shape},{},{alpha},{},{q},{native_rank},{nearest_rank},{exact_native},{exact_nearest},{estimate},{native_error},{nearest_error},{within},{span},{bin_limit},{collapsed},{panicked}",
            g.gp,
            sorted.len()
        );
    }
}

pub fn audit() {
    println!(
        "implementation,shape,gp,alpha,samples,quantile,native_rank,nearest_rank,exact_native,exact_nearest,estimate,relative_error_native,relative_error_nearest,within_native_bound,logical_bin_span,bin_limit,collapse_detected,quantile_panicked"
    );
    for (gp, sigfig) in [(7, 2), (10, 3)] {
        let g = Geometry {
            gp,
            sigfig,
            max_power: 30,
        };
        for shape in [
            "constant",
            "lognormal",
            "log_uniform",
            "wide_tail",
            "wide_tail_descending",
        ] {
            let data = if shape.starts_with("wide_tail") {
                let mut v = vec![1; 4096];
                v[4095] = g.high();
                if shape.ends_with("descending") {
                    v.reverse();
                }
                v
            } else {
                values(shape, 4096, g, 42)
            };
            let mut d = dense(g);
            let mut s = sparse(g);
            let mut c = collapsing(g);
            for &v in &data {
                d.add(v as f64);
                s.add(v as f64);
                c.add(v as f64);
            }
            let mut sorted = data;
            sorted.sort_unstable();
            audit_rows("dds_dense", shape, g, &sorted, &d, 0, false);
            audit_rows("dds_sparse", shape, g, &sorted, &s, 0, false);
            audit_rows(
                "dds_collapsing_2048",
                shape,
                g,
                &sorted,
                &c,
                2048,
                c.positive_store().is_collapsed(),
            );
        }
    }
}
