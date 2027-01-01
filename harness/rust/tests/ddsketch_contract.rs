use ddsketch::canonical::store::Store;
use ddsketch::canonical::{DDSketch, mapping::LogarithmicMapping};
use histogram_study::{Geometry, dds, values};

fn check<S: Store>(mut h: DDSketch<LogarithmicMapping, S>, data: &[u64]) {
    assert_eq!(h.quantile(0.5), None);
    for &v in data {
        h.add(v as f64);
    }
    assert_eq!(h.count(), data.len() as u64);
    let mut sorted = data.to_vec();
    sorted.sort_unstable();
    for q in [0.0, 0.5, 0.9, 0.99, 0.999, 1.0] {
        let expected = sorted[(q * (data.len() - 1) as f64).round_ties_even() as usize] as f64;
        let got = h.quantile(q).unwrap();
        assert!(
            (got - expected).abs() <= expected * h.relative_accuracy() * (1.0 + 1e-9),
            "q={q}: {got} vs {expected}"
        );
    }
    assert!(h.quantile(-0.1).is_none());
    assert!(h.quantile(f64::NAN).is_none());
    let other = h.clone();
    h.merge(&other);
    assert_eq!(h.count(), 2 * data.len() as u64);
    assert_eq!(other.count(), data.len() as u64);
    h.clear();
    assert_eq!(h.count(), 0);
    assert_eq!(h.quantile(0.5), None);
    h.add_n(17.0, 1u64 << 32);
    assert_eq!(h.count(), 1u64 << 32);
    assert!(
        (h.quantile(0.99).unwrap() - 17.0).abs() <= 17.0 * h.relative_accuracy() * (1.0 + 1e-9)
    );
}

#[test]
fn noncollapsing_candidates_preserve_counts_and_native_rank_accuracy() {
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
            "ascending",
            "descending",
        ] {
            let data = values(shape, 4096, g, 42);
            check(dds::dense(g), &data);
            check(dds::sparse(g), &data);
        }
    }
}

#[test]
fn accuracy_budget_and_rank_difference_are_explicit() {
    let g = Geometry {
        gp: 7,
        sigfig: 2,
        max_power: 30,
    };
    assert_eq!(dds::relative_accuracy(g), 1.0 / 128.0);
    let mut h = dds::dense(g);
    for v in [1.0, 10.0, 100.0, 1000.0] {
        h.add(v);
    }
    // Native round-to-even picks index 2; nearest rank picks index 1.
    assert!((h.quantile(0.5).unwrap() - 100.0).abs() < 1.0);
    assert_eq!(
        histogram_study::exact_quantile(&[1, 10, 100, 1000], 0.5),
        10
    );
}

#[test]
fn default_bin_cap_is_not_an_unconditional_accuracy_guarantee() {
    let g = Geometry {
        gp: 10,
        sigfig: 3,
        max_power: 30,
    };
    let mut bounded = dds::collapsing(g);
    let mut unbounded = dds::dense(g);
    for h in [&mut unbounded] {
        h.add_n(1.0, 100);
        h.add((1u64 << 30) as f64);
    }
    bounded.add((1u64 << 30) as f64);
    bounded.add_n(1.0, 100);
    assert_eq!(bounded.count(), unbounded.count());
    assert!((unbounded.quantile(0.5).unwrap() - 1.0).abs() <= dds::relative_accuracy(g));
    assert!((bounded.quantile(0.5).unwrap() - 1.0).abs() > dds::relative_accuracy(g));
}

#[test]
fn collapsing_store_keeps_every_count_after_a_large_upward_jump() {
    // Saluki issue 2596, fixed in PR 2654 (the pinned revision includes it):
    // a distant high value used to be dropped from the bins while still
    // counted, and quantile(1.0) then panicked. The fixed store keeps the
    // observation and resolves the maximum within the configured accuracy.
    let g = Geometry {
        gp: 10,
        sigfig: 3,
        max_power: 30,
    };
    let mut h = dds::collapsing(g);
    h.add_n(1.0, 100);
    h.add(g.high() as f64);
    assert!(h.positive_store().is_collapsed());
    assert_eq!(h.count(), 101);
    assert_eq!(
        h.positive_store()
            .to_proto()
            .contiguousBinCounts
            .iter()
            .sum::<f64>(),
        101.0
    );
    let maximum = h.quantile(1.0).expect("maximum quantile must resolve");
    let expected = g.high() as f64;
    assert!((maximum - expected).abs() <= expected * dds::relative_accuracy(g) * (1.0 + 1e-9));
    // Both insertion orders now produce the same collapsed sketch.
    let mut reversed = dds::collapsing(g);
    reversed.add(g.high() as f64);
    reversed.add_n(1.0, 100);
    for q in [0.0, 0.5, 0.95, 1.0] {
        assert_eq!(reversed.quantile(q), h.quantile(q), "q={q}");
    }
}
