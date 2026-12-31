use histogram_study::{Geometry, exact_quantile, values};

#[test]
fn streams_have_requested_length_range_and_reproducibility() {
    let g = Geometry {
        gp: 10,
        max_power: 30,
        sigfig: 3,
    };
    for shape in [
        "constant",
        "narrow",
        "lognormal",
        "bimodal",
        "log_uniform",
        "ascending",
        "descending",
    ] {
        let data = values(shape, 8192, g, 42);
        assert_eq!(data.len(), 8192, "{shape}");
        assert!(data.iter().all(|v| *v <= g.high()));
        assert_eq!(data, values(shape, 8192, g, 42));
    }
}

#[test]
fn oracle_uses_nearest_rank_including_endpoints() {
    let v = [9, 1, 7, 3];
    assert_eq!(exact_quantile(&v, 0.0), 1);
    assert_eq!(exact_quantile(&v, 0.5), 3);
    assert_eq!(exact_quantile(&v, 0.99), 9);
    assert_eq!(exact_quantile(&v, 1.0), 9);
}

#[test]
fn matched_geometry_agrees_at_every_bucket_boundary() {
    for (gp, sigfig) in [(7, 2), (10, 3)] {
        for max_power in [24, 30, 40] {
            let g = Geometry {
                gp,
                max_power,
                sigfig,
            };
            let a = iop::Histogram::new(gp, max_power).unwrap();
            let b = hdr_pr::Histogram::<u64>::new_with_bounds(1, g.high(), sigfig).unwrap();
            assert_eq!(a.as_slice().len(), b.distinct_values());
            for bucket in a.iter() {
                assert_eq!(bucket.start(), b.lowest_equivalent(bucket.start()));
                assert_eq!(bucket.end(), b.highest_equivalent(bucket.start()));
            }
        }
    }
}

#[test]
fn all_query_representations_contain_exact_rank_and_agree() {
    let g = Geometry {
        gp: 10,
        max_power: 30,
        sigfig: 3,
    };
    for shape in ["constant", "narrow", "lognormal", "bimodal", "log_uniform"] {
        let v = values(shape, 4096, g, 42);
        assert!(!v.is_empty());
        let mut a = iop::Histogram::new(g.gp, g.max_power).unwrap();
        let mut b = hdr_pr::Histogram::<u64>::new_with_bounds(1, g.high(), g.sigfig).unwrap();
        let mut c =
            hdr_pr::packed::PackedHistogram::new_with_bounds(1, g.high(), g.sigfig).unwrap();
        for &x in &v {
            a.increment(x).unwrap();
            b.record(x).unwrap();
            c.record(x).unwrap();
        }
        let sparse = iop::SparseHistogram::from(&a);
        let cum = iop::CumulativeROHistogram::from(&a);
        let cum32 = iop::CumulativeROHistogram32::try_from(&a).unwrap();
        for q in [0.0, 0.5, 0.9, 0.99, 0.999, 1.0] {
            let exact = exact_quantile(&v, q);
            let key = iop::Quantile::new(q).unwrap();
            let r = a.quantile(q).unwrap().unwrap();
            let bucket = r.get(&key).unwrap();
            assert!(bucket.start() <= exact && exact <= bucket.end());
            let expected = if q == 0.0 {
                bucket.start()
            } else {
                bucket.end()
            };
            assert_eq!(expected, b.value_at_quantile(q));
            assert_eq!(expected, c.value_at_quantile(q));
            for result in [sparse.quantile(q), cum.quantile(q), cum32.quantile(q)] {
                let result = result.unwrap().unwrap();
                assert_eq!(bucket, result.get(&key).unwrap());
            }
        }
    }
}

#[test]
fn packed_counter_width_transitions_preserve_weighted_counts() {
    let mut h = hdr_pr::packed::PackedHistogram::new_with_bounds(1, (1 << 30) - 1, 3).unwrap();
    for (count, width) in [(255, 1), (256, 2), (65536, 4), (1u64 << 32, 8)] {
        let mut h2 = hdr_pr::packed::PackedHistogram::new_with_bounds(1, (1 << 30) - 1, 3).unwrap();
        h2.record_n(1000, count).unwrap();
        assert_eq!(h2.count_width(), width);
        assert_eq!(h2.count_at(1000), count);
        assert_eq!(h2.len(), count);
        h.record_n(1000, count).unwrap();
    }
    assert_eq!(h.count_at(1000), 255 + 256 + 65536 + (1u64 << 32));
}

#[test]
fn analytical_merge_and_downsample_preserve_counts_and_quantile_buckets() {
    let g = Geometry {
        gp: 10,
        max_power: 30,
        sigfig: 3,
    };
    let data = values("lognormal", 4096, g, 42);
    let mut reference = iop::Histogram::new(7, 30).unwrap();
    let mut dense = iop::Histogram::new(10, 30).unwrap();
    let mut sparse = iop::SparseHistogram::new(10, 30).unwrap();
    let mut hdr_sum = hdr::Histogram::<u64>::new_with_bounds(1, g.high(), 3).unwrap();
    for part in data.chunks(512) {
        let mut d = iop::Histogram::new(10, 30).unwrap();
        let mut h = hdr::Histogram::<u64>::new_with_bounds(1, g.high(), 3).unwrap();
        for &v in part {
            d.increment(v).unwrap();
            h.record(v).unwrap();
            reference.increment(v).unwrap();
        }
        dense = dense.checked_add(&d).unwrap();
        sparse = sparse.checked_add(&iop::SparseHistogram::from(&d)).unwrap();
        hdr_sum.add(&h).unwrap();
    }
    assert_eq!(dense.as_slice().iter().sum::<u64>(), 4096);
    assert_eq!(sparse.count().iter().sum::<u64>(), 4096);
    assert_eq!(hdr_sum.len(), 4096);
    assert_eq!(dense.downsample(7).unwrap(), reference);
    for q in [0.5, 0.99, 0.999, 1.0] {
        let d = dense.quantile(q).unwrap().unwrap();
        let s = sparse.quantile(q).unwrap().unwrap();
        let key = iop::Quantile::new(q).unwrap();
        assert_eq!(d.get(&key), s.get(&key));
        assert_eq!(d.get(&key).unwrap().end(), hdr_sum.value_at_quantile(q));
    }
}
