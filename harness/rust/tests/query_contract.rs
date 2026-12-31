use histogram_study::query::{Api, Snapshot};

#[test]
fn calibration_covers_full_banks_and_request_distribution() {
    use histogram_study::query::{complete_iterations, request_index};
    for bank in [1, 2048] {
        for estimate in [1, 100, 2049, 100000] {
            let n = complete_iterations(estimate, bank);
            assert!(n >= bank.max(256));
            assert_eq!(n % bank.max(256), 0);
        }
        let mut frequencies = [0; 256];
        for cursor in 0..bank.max(256) {
            frequencies[request_index(cursor, bank)] += 1;
        }
        assert!(frequencies.iter().all(|&n| n == bank.max(256) / 256));
    }
}

#[test]
fn all_query_adapters_return_identical_ordered_buckets() {
    for width in [32, 64] {
        for shape in [
            "empty",
            "occupied1",
            "occupied8",
            "occupied4096",
            "lognormal",
        ] {
            let snapshot = Snapshot::new(width, shape);
            for qs in [&[0.99][..], &[1.0, 0.0, 0.5, 0.99, 0.5][..]] {
                let mut expected = [None; 5];
                snapshot.query(Api::Map, qs, &mut expected);
                for api in [Api::Map, Api::Scalar, Api::Buffer] {
                    let mut actual = [None; 5];
                    snapshot.query(api, qs, &mut actual);
                    assert_eq!(actual, expected, "{width} {shape} {api:?}");
                }
                if shape == "empty" {
                    assert_eq!(expected, [None; 5]);
                } else {
                    assert!(expected[..qs.len()].iter().all(Option::is_some));
                }
            }
        }
    }
}

#[test]
fn snapshot_geometry_and_rank_are_checked_independently() {
    for width in [32, 64] {
        let snapshot = Snapshot::new(width, "occupied8");
        let mut output = [None; 5];
        snapshot.query(Api::Map, &[0.0, 0.5, 1.0], &mut output);
        let config = iop::Config::new(10, 30).unwrap();
        for (slot, index) in output.iter().zip([0, 3, 7]) {
            let bucket = slot.unwrap();
            let dense = iop::Histogram::new(10, 30).unwrap();
            let expected = dense
                .iter()
                .nth(index * config.total_buckets() / 8)
                .unwrap();
            assert_eq!(bucket, (expected.start(), expected.end(), 1));
        }
    }
}
