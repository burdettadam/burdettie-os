use burdettie_macho_core::mapping::*;

fn extent(address: u64, size: u64, file_size: u64) -> Extent {
    Extent {
        address,
        size,
        offset: 0,
        file_size,
    }
}

#[test]
fn direct_copy_and_anonymous_tails() {
    for page in [4096, 16384, 65536] {
        let ex = extent(0, 2 * page + 1, 300);
        let p = ex.layout(300, 0, page, 1).unwrap();
        assert_eq!(p.pages, 0..3 * page);
        assert_eq!(p.zero, 300..page);
        assert_eq!(p.anonymous, page..3 * page);
        assert!(!p.copy);
        let sub = ex.layout(300, 1, page, 1).unwrap();
        assert!(sub.copy);
        assert_eq!(sub.zero, 300..2 * page + 1);
        assert_eq!(
            extent(0, 1, 0)
                .layout(0, 0, page, page.max(16384))
                .unwrap()
                .end,
            page.max(16384)
        );
    }
}

#[test]
fn invalid_extents_fail_before_placement() {
    assert!(extent(0, 1, 2).validate(3).is_err());
    assert!(extent(0, 7, 6).validate(5).is_err());
    assert!(extent(u64::MAX, 1, 0).validate(0).is_err());
    assert!(extent(0, u64::MAX, 0).layout(0, 0, 4096, 1).is_err());
    assert!(extent(0, 1, 1).layout(1, u64::MAX, 4096, 1).is_err());
    assert!(extent(0, 1, 1).layout(1, 0, 3000, 1).is_err());
    let mut span = Span::default();
    span.include(extent(8192, 1, 0), 0).unwrap();
    span.include(extent(0, 1, 0), 0).unwrap();
    assert_eq!(span.reservation(4096).unwrap(), 0..12288);
}

#[test]
fn interval_sweep_matches_a_page_model() {
    for offset in 0..9 {
        for mask in 0..8 {
            let ranges = [
                Run {
                    start: offset,
                    end: offset + 3,
                    bits: mask,
                },
                Run {
                    start: 1,
                    end: 5,
                    bits: 5,
                },
                Run {
                    start: 3,
                    end: 6,
                    bits: 1,
                },
            ];
            let runs: Vec<_> = protection_runs(&ranges).collect();
            for p in 0..12 {
                let at = |r: &&Run| r.start <= p && p < r.end;
                assert_eq!(
                    runs.iter().find(at).map(|r| r.bits),
                    ranges
                        .iter()
                        .filter(at)
                        .map(|r| r.bits)
                        .reduce(|a, b| a | b)
                );
            }
            assert!(runs.windows(2).all(
                |w| w[0].end < w[1].start || (w[0].end == w[1].start && w[0].bits != w[1].bits)
            ));
        }
    }
    assert_eq!(
        protection_runs(&[Run {
            start: 0,
            end: u64::MAX,
            bits: 0
        }])
        .count(),
        1
    );
}

#[test]
fn large_ordered_and_unordered_ranges_match_page_model() {
    // Include gaps, zero masks, reversed and empty ranges, identical starts,
    // and nested/long-lived ranges; no input ordering is required.
    for seed in 0..32 {
        let mut input: Vec<_> = (0..64)
            .map(|i| {
                let start = (i * 7 + seed * 3) % 48;
                let end = (i * 11 + seed * 5) % 64;
                Run {
                    start,
                    end,
                    bits: if i % 7 == 0 { 0 } else { 1 << (i % 32) },
                }
            })
            .collect();
        for ordered in [false, true] {
            if ordered {
                input.sort_by_key(|r| r.start);
            }
            let output: Vec<_> = protection_runs(&input).collect();
            for page in 0..64 {
                let contains = |r: &&Run| r.start <= page && page < r.end;
                let expected = input
                    .iter()
                    .filter(contains)
                    .map(|r| r.bits)
                    .reduce(|a, b| a | b);
                assert_eq!(
                    output.iter().find(contains).map(|r| r.bits),
                    expected,
                    "seed={seed} ordered={ordered} page={page}"
                );
            }
            assert!(output.iter().all(|r| r.start < r.end));
            assert!(output.windows(2).all(
                |w| w[0].end < w[1].start || (w[0].end == w[1].start && w[0].bits != w[1].bits)
            ));
        }
    }
    let input = [Run {
        start: u64::MAX - 1,
        end: u64::MAX,
        bits: 0,
    }; 64];
    assert_eq!(protection_runs(&input).collect::<Vec<_>>(), vec![input[0]]);
}
