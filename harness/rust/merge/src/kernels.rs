//! Experimental checked dense merge kernels; not a released histogram API.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeError {
    LengthMismatch,
    CountOverflow,
    OffsetOverflow,
}

macro_rules! define_kernels {
    ($count:ty, $pair:ident, $many:ident, $trimmed:ident) => {
        /// Adds one compatible dense source, preserving `dst` on every error.
        /// The validation reduction deliberately has no per-bucket early exit.
        pub fn $pair(dst: &mut [$count], src: &[$count]) -> Result<(), MergeError> {
            if dst.len() != src.len() {
                return Err(MergeError::LengthMismatch);
            }
            let overflow = dst.iter().zip(src).fold(false, |overflow, (&a, &b)| {
                overflow | a.overflowing_add(b).1
            });
            if overflow {
                return Err(MergeError::CountOverflow);
            }
            for (a, &b) in dst.iter_mut().zip(src) {
                *a = a.wrapping_add(b);
            }
            Ok(())
        }

        /// Validates all source lengths and accumulated bucket sums before writing.
        /// Both passes visit each bucket across sources and allocate no scratch space.
        pub fn $many(dst: &mut [$count], sources: &[&[$count]]) -> Result<(), MergeError> {
            if sources.iter().any(|src| src.len() != dst.len()) {
                return Err(MergeError::LengthMismatch);
            }
            let mut overflow = false;
            for (i, &initial) in dst.iter().enumerate() {
                let mut sum = initial;
                for src in sources {
                    let (next, did_overflow) = sum.overflowing_add(src[i]);
                    overflow |= did_overflow;
                    sum = next;
                }
            }
            if overflow {
                return Err(MergeError::CountOverflow);
            }
            for (i, count) in dst.iter_mut().enumerate() {
                let mut sum = *count;
                for src in sources {
                    sum = sum.wrapping_add(src[i]);
                }
                *count = sum;
            }
            Ok(())
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $trimmed {
            pub offset: usize,
            pub counts: Vec<$count>,
        }

        impl $trimmed {
            /// Copies the occupied interval, retaining interior zero buckets.
            /// An all-zero input has the canonical empty representation at offset 0.
            pub fn from_dense(counts: &[$count]) -> Self {
                match counts.iter().position(|&count| count != 0) {
                    None => Self {
                        offset: 0,
                        counts: Vec::new(),
                    },
                    Some(start) => {
                        let end = counts.iter().rposition(|&count| count != 0).unwrap() + 1;
                        Self {
                            offset: start,
                            counts: counts[start..end].to_vec(),
                        }
                    }
                }
            }

            /// Merges into a newly allocated union of all nonempty source ranges.
            /// Offsets refer to the same externally established bucket geometry.
            pub fn checked_merge_many(sources: &[Self]) -> Result<Self, MergeError> {
                let mut start = usize::MAX;
                let mut end = 0usize;
                for src in sources.iter().filter(|src| !src.counts.is_empty()) {
                    let src_end = src
                        .offset
                        .checked_add(src.counts.len())
                        .ok_or(MergeError::OffsetOverflow)?;
                    start = start.min(src.offset);
                    end = end.max(src_end);
                }
                if start == usize::MAX {
                    return Ok(Self {
                        offset: 0,
                        counts: Vec::new(),
                    });
                }
                let len = end.checked_sub(start).ok_or(MergeError::OffsetOverflow)?;
                let mut counts = vec![0 as $count; len];
                for src in sources.iter().filter(|src| !src.counts.is_empty()) {
                    let relative_start = src
                        .offset
                        .checked_sub(start)
                        .ok_or(MergeError::OffsetOverflow)?;
                    let relative_end = relative_start
                        .checked_add(src.counts.len())
                        .ok_or(MergeError::OffsetOverflow)?;
                    for (dst, &value) in counts[relative_start..relative_end]
                        .iter_mut()
                        .zip(&src.counts)
                    {
                        *dst = dst.checked_add(value).ok_or(MergeError::CountOverflow)?;
                    }
                }
                Ok(Self {
                    offset: start,
                    counts,
                })
            }
        }
    };
}

define_kernels!(
    u64,
    checked_add_reduce_u64,
    checked_merge_many_u64,
    Trimmed64
);
define_kernels!(
    u32,
    checked_add_reduce_u32,
    checked_merge_many_u32,
    Trimmed32
);

macro_rules! define_carry_kernels {
    ($count:ty, $pair:ident, $many:ident) => {
        /// Checks the carry out of the top bit using bitwise operations only.
        /// This avoids unsigned per-lane comparison in the validation reduction.
        pub fn $pair(dst: &mut [$count], src: &[$count]) -> Result<(), MergeError> {
            if dst.len() != src.len() {
                return Err(MergeError::LengthMismatch);
            }
            let carry = dst.iter().zip(src).fold(0 as $count, |carry, (&a, &b)| {
                let sum = a.wrapping_add(b);
                carry | (a & b) | ((a | b) & !sum)
            });
            if carry & ((1 as $count) << (<$count>::BITS - 1)) != 0 {
                return Err(MergeError::CountOverflow);
            }
            for (a, &b) in dst.iter_mut().zip(src) {
                *a = a.wrapping_add(b);
            }
            Ok(())
        }

        /// Uses 64-counter stack blocks and contiguous lanes within each source.
        /// All blocks validate before a second pass recomputes and commits sums.
        pub fn $many(dst: &mut [$count], sources: &[&[$count]]) -> Result<(), MergeError> {
            const BLOCK: usize = 64;
            if sources.iter().any(|src| src.len() != dst.len()) {
                return Err(MergeError::LengthMismatch);
            }
            let mut sums = [0 as $count; BLOCK];
            let mut carry = 0 as $count;
            for (block_index, block) in dst.chunks(BLOCK).enumerate() {
                let start = block_index * BLOCK;
                let end = start + block.len();
                sums[..block.len()].copy_from_slice(block);
                for src in sources {
                    for (a, &b) in sums[..block.len()].iter_mut().zip(&src[start..end]) {
                        let sum = a.wrapping_add(b);
                        carry |= (*a & b) | ((*a | b) & !sum);
                        *a = sum;
                    }
                }
            }
            if carry & ((1 as $count) << (<$count>::BITS - 1)) != 0 {
                return Err(MergeError::CountOverflow);
            }
            for (block_index, block) in dst.chunks_mut(BLOCK).enumerate() {
                let start = block_index * BLOCK;
                let end = start + block.len();
                sums[..block.len()].copy_from_slice(block);
                for src in sources {
                    for (a, &b) in sums[..block.len()].iter_mut().zip(&src[start..end]) {
                        *a = a.wrapping_add(b);
                    }
                }
                block.copy_from_slice(&sums[..block.len()]);
            }
            Ok(())
        }
    };
}

define_carry_kernels!(u64, checked_add_carry_u64, checked_merge_blocked_u64);
define_carry_kernels!(u32, checked_add_carry_u32, checked_merge_blocked_u32);

macro_rules! define_owned_sum {
    ($count:ty, $sum:ident) => {
        /// Allocates one full-length result and accumulates sources in a single pass.
        /// An error discards the private partial output; all inputs remain unchanged.
        pub fn $sum(sources: &[&[$count]]) -> Result<Vec<$count>, MergeError> {
            let Some(first) = sources.first() else {
                return Ok(Vec::new());
            };
            if sources.iter().any(|src| src.len() != first.len()) {
                return Err(MergeError::LengthMismatch);
            }
            let mut counts = vec![0 as $count; first.len()];
            for src in sources {
                for (dst, &value) in counts.iter_mut().zip(*src) {
                    *dst = dst.checked_add(value).ok_or(MergeError::CountOverflow)?;
                }
            }
            Ok(counts)
        }
    };
}

define_owned_sum!(u64, checked_sum_dense_u64);
define_owned_sum!(u32, checked_sum_dense_u32);

#[cfg(test)]
macro_rules! owned_sum_tests {
    ($module:ident, $count:ty, $sum:ident) => {
        mod $module {
            use super::*;

            #[test]
            fn empty_sources_and_empty_buckets_produce_empty_output() {
                assert_eq!($sum(&[]), Ok(vec![]));
                assert_eq!($sum(&[&[], &[]]), Ok(vec![]));
            }

            #[test]
            fn sums_owned_output_without_mutating_sources() {
                let sources = [vec![1, 2, 0], vec![0, 3, 4], vec![5, 0, 6]];
                let before = sources.clone();
                let refs: Vec<&[$count]> = sources.iter().map(Vec::as_slice).collect();
                assert_eq!($sum(&refs), Ok(vec![6, 5, 10]));
                assert_eq!($sum(&[&[<$count>::MAX - 1], &[1]]), Ok(vec![<$count>::MAX]));
                assert_eq!(sources, before);
            }

            #[test]
            fn rejects_mismatched_lengths_without_mutating_sources() {
                for malformed in [vec![1], vec![1, 2, 3]] {
                    let sources = [vec![10, 20], malformed];
                    let before = sources.clone();
                    let refs: Vec<&[$count]> = sources.iter().map(Vec::as_slice).collect();
                    assert_eq!($sum(&refs), Err(MergeError::LengthMismatch));
                    assert_eq!(sources, before);
                }
            }

            #[test]
            fn accumulated_overflow_discards_output_and_preserves_sources() {
                for overflow_at in 0..129 {
                    let mut sources = [vec![10; 129], vec![1; 129], vec![2; 129]];
                    sources[0][overflow_at] = <$count>::MAX - 2;
                    let before = sources.clone();
                    let refs: Vec<&[$count]> = sources.iter().map(Vec::as_slice).collect();
                    assert_eq!($sum(&refs), Err(MergeError::CountOverflow));
                    assert_eq!(sources, before);
                }
            }
        }
    };
}

#[cfg(test)]
owned_sum_tests!(tests_owned_u64, u64, checked_sum_dense_u64);
#[cfg(test)]
owned_sum_tests!(tests_owned_u32, u32, checked_sum_dense_u32);

#[cfg(test)]
macro_rules! kernel_tests {
    ($module:ident, $count:ty, $pair:ident, $many:ident, $trimmed:ident) => {
        mod $module {
            use super::*;

            #[test]
            fn pair_accepts_empty_slices() {
                assert_eq!($pair(&mut [], &[]), Ok(()));
            }

            #[test]
            fn pair_matches_wide_integer_sums() {
                let mut seed = 0x7a25_12c9_3610_e14du64;
                for len in [1, 2, 7, 16, 63, 257] {
                    let mut lhs = Vec::new();
                    let mut rhs = Vec::new();
                    let mut expected = Vec::new();
                    for _ in 0..len {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                        let a = seed as $count / 2;
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                        let b = seed as $count / 2;
                        lhs.push(a);
                        rhs.push(b);
                        expected.push((a as u128 + b as u128) as $count);
                    }
                    assert_eq!($pair(&mut lhs, &rhs), Ok(()));
                    assert_eq!(lhs, expected);
                }
                let mut boundary = [<$count>::MAX - 1];
                assert_eq!($pair(&mut boundary, &[1]), Ok(()));
                assert_eq!(boundary, [<$count>::MAX]);
            }

            #[test]
            fn pair_rejects_either_length_mismatch_before_mutation() {
                for src in [&[1][..], &[1, 1, 1][..]] {
                    let mut dst = [10, 20];
                    assert_eq!($pair(&mut dst, src), Err(MergeError::LengthMismatch));
                    assert_eq!(dst, [10, 20]);
                }
            }

            #[test]
            fn pair_overflow_at_every_position_preserves_destination() {
                for len in [17, 31, 32, 63, 64, 129] {
                    for overflow_at in 0..len {
                        let mut dst = vec![10; len];
                        dst[overflow_at] = <$count>::MAX;
                        let before = dst.clone();
                        assert_eq!(
                            $pair(&mut dst, &vec![1; len]),
                            Err(MergeError::CountOverflow)
                        );
                        assert_eq!(dst, before, "length {len}, overflow bucket {overflow_at}");
                    }
                }
            }

            #[test]
            fn bulk_accepts_empty_sources_and_buckets() {
                let mut dst = [10, 20];
                assert_eq!($many(&mut dst, &[]), Ok(()));
                assert_eq!(dst, [10, 20]);
                assert_eq!($many(&mut [], &[&[], &[]]), Ok(()));
            }

            #[test]
            fn bulk_matches_wide_integer_sums() {
                let mut seed = 0xb385_f159_a7d2_603cu64;
                for source_count in [2, 8, 64] {
                    let mut dst = vec![7; 67];
                    let mut expected = vec![7u128; 67];
                    let sources: Vec<Vec<$count>> = (0..source_count)
                        .map(|_| {
                            (0..67)
                                .map(|i| {
                                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                                    let count = seed as $count / 128;
                                    expected[i] += count as u128;
                                    count
                                })
                                .collect()
                        })
                        .collect();
                    let refs: Vec<&[$count]> = sources.iter().map(Vec::as_slice).collect();
                    assert_eq!($many(&mut dst, &refs), Ok(()));
                    assert_eq!(dst.iter().map(|&n| n as u128).collect::<Vec<_>>(), expected);
                }
            }

            #[test]
            fn bulk_checks_all_lengths_before_mutation() {
                for malformed in [&[1][..], &[1, 1, 1][..]] {
                    let mut dst = [10, 20];
                    assert_eq!(
                        $many(&mut dst, &[&[1, 2], malformed]),
                        Err(MergeError::LengthMismatch)
                    );
                    assert_eq!(dst, [10, 20]);
                }
            }

            #[test]
            fn bulk_accumulated_overflow_at_every_position_preserves_destination() {
                for len in [17, 31, 32, 63, 64, 129] {
                    for overflow_at in 0..len {
                        let mut dst = vec![10; len];
                        dst[overflow_at] = <$count>::MAX - 2;
                        let before = dst.clone();
                        assert_eq!(
                            $many(&mut dst, &[&vec![1; len], &vec![2; len], &vec![3; len]]),
                            Err(MergeError::CountOverflow)
                        );
                        assert_eq!(dst, before, "length {len}, overflow bucket {overflow_at}");
                    }
                }
            }

            #[test]
            fn trimmed_conversion_preserves_interior_zeros_and_absolute_offset() {
                assert_eq!(
                    $trimmed::from_dense(&[0, 0, 3, 0, 5, 0]),
                    $trimmed {
                        offset: 2,
                        counts: vec![3, 0, 5]
                    }
                );
                assert_eq!(
                    $trimmed::from_dense(&[3, 0, 5]),
                    $trimmed {
                        offset: 0,
                        counts: vec![3, 0, 5]
                    }
                );
                for dense in [&[][..], &[0, 0, 0][..]] {
                    assert_eq!(
                        $trimmed::from_dense(dense),
                        $trimmed {
                            offset: 0,
                            counts: vec![]
                        }
                    );
                }
            }

            #[test]
            fn trimmed_merges_overlapping_ranges_without_changing_sources() {
                let sources = [
                    $trimmed {
                        offset: 4,
                        counts: vec![7, 8],
                    },
                    $trimmed {
                        offset: 2,
                        counts: vec![1, 0, 2],
                    },
                    $trimmed {
                        offset: 3,
                        counts: vec![3, 4],
                    },
                ];
                let before = sources.clone();
                assert_eq!(
                    $trimmed::checked_merge_many(&sources),
                    Ok($trimmed {
                        offset: 2,
                        counts: vec![1, 3, 13, 8]
                    })
                );
                assert_eq!(sources, before);
            }

            #[test]
            fn trimmed_merges_disjoint_ranges_with_zero_gap() {
                let sources = [
                    $trimmed {
                        offset: 5,
                        counts: vec![4],
                    },
                    $trimmed {
                        offset: 1,
                        counts: vec![2],
                    },
                ];
                assert_eq!(
                    $trimmed::checked_merge_many(&sources),
                    Ok($trimmed {
                        offset: 1,
                        counts: vec![2, 0, 0, 0, 4]
                    })
                );
            }

            #[test]
            fn trimmed_ignores_empty_sources_in_union() {
                let empty = $trimmed {
                    offset: usize::MAX,
                    counts: vec![],
                };
                assert_eq!(
                    $trimmed::checked_merge_many(&[]),
                    Ok($trimmed {
                        offset: 0,
                        counts: vec![]
                    })
                );
                assert_eq!(
                    $trimmed::checked_merge_many(&[empty.clone()]),
                    Ok($trimmed {
                        offset: 0,
                        counts: vec![]
                    })
                );
                let occupied = $trimmed {
                    offset: 4,
                    counts: vec![2],
                };
                assert_eq!(
                    $trimmed::checked_merge_many(&[empty, occupied.clone()]),
                    Ok(occupied)
                );
            }

            #[test]
            fn trimmed_count_overflow_preserves_sources() {
                for overflow_at in 0..3 {
                    let mut sources = [
                        $trimmed {
                            offset: 4,
                            counts: vec![10; 3],
                        },
                        $trimmed {
                            offset: 4,
                            counts: vec![1; 3],
                        },
                        $trimmed {
                            offset: 4,
                            counts: vec![2; 3],
                        },
                    ];
                    sources[0].counts[overflow_at] = <$count>::MAX - 2;
                    let before = sources.clone();
                    assert_eq!(
                        $trimmed::checked_merge_many(&sources),
                        Err(MergeError::CountOverflow)
                    );
                    assert_eq!(sources, before);
                }
            }

            #[test]
            fn trimmed_rejects_unrepresentable_exclusive_end() {
                for (offset, counts) in [(usize::MAX, vec![1]), (usize::MAX - 1, vec![1, 2])] {
                    let sources = [$trimmed { offset, counts }];
                    let before = sources.clone();
                    assert_eq!(
                        $trimmed::checked_merge_many(&sources),
                        Err(MergeError::OffsetOverflow)
                    );
                    assert_eq!(sources, before);
                }
            }

            #[test]
            fn trimmed_accepts_largest_representable_exclusive_end() {
                let source = $trimmed {
                    offset: usize::MAX - 1,
                    counts: vec![7],
                };
                assert_eq!($trimmed::checked_merge_many(&[source.clone()]), Ok(source));
            }
        }
    };
}

#[cfg(test)]
kernel_tests!(
    tests_u64,
    u64,
    checked_add_reduce_u64,
    checked_merge_many_u64,
    Trimmed64
);
#[cfg(test)]
kernel_tests!(
    tests_u32,
    u32,
    checked_add_reduce_u32,
    checked_merge_many_u32,
    Trimmed32
);

#[cfg(test)]
kernel_tests!(
    tests_carry_blocked_u64,
    u64,
    checked_add_carry_u64,
    checked_merge_blocked_u64,
    Trimmed64
);
#[cfg(test)]
kernel_tests!(
    tests_carry_blocked_u32,
    u32,
    checked_add_carry_u32,
    checked_merge_blocked_u32,
    Trimmed32
);
