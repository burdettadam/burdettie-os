//! Synthetic wire records. No platform SDK or executable fixtures required.
use burdettie_macho_core::{is_fat, Error, Image, Universal};

fn table(wide: bool, little: bool, rows: &[(u64, u64)]) -> Vec<u8> {
    let word = |x: u32| {
        if little {
            x.to_le_bytes()
        } else {
            x.to_be_bytes()
        }
    };
    let mut out = word(if wide { 0xcafebabf } else { 0xcafebabe }).to_vec();
    out.extend(word(rows.len() as u32));
    for &(offset, size) in rows {
        out.extend(word(18));
        out.extend(word(0x8000000a));
        for value in [offset, size] {
            if wide {
                out.extend(if little {
                    value.to_le_bytes()
                } else {
                    value.to_be_bytes()
                });
            } else {
                out.extend(word(value.try_into().unwrap()));
            }
        }
        out.extend(word(14));
        if wide {
            out.extend(word(0))
        }
    }
    out
}

#[test]
fn all_universal_formats_allow_unaligned_prefixes() {
    for wide in [false, true] {
        for little in [false, true] {
            let start = if wide { 0x1_0000_4000 } else { 0x4000 };
            let size = 0x1234;
            let mut bytes = vec![0];
            bytes.extend(table(wide, little, &[(start, size)]));
            let prefix = &bytes[1..];
            assert!(is_fat(prefix));
            for i in 0..prefix.len() {
                assert!(Universal::parse(&prefix[..i], start + size, 64).is_err());
            }
            let t = Universal::parse(prefix, start + size, 64).unwrap();
            let a = t.candidates().next().unwrap().unwrap();
            assert_eq!(
                (a.index, a.cpu, a.subtype, a.offset, a.size, a.align),
                (0, 18, 0x8000000a, start, size, 14)
            );
        }
    }
}

#[test]
fn invalid_rows_remain_distinct_from_a_bad_table() {
    let bytes = table(
        true,
        false,
        &[(0, 1), (200, 0), (u64::MAX - 1, 3), (300, 20)],
    );
    let t = Universal::parse(&bytes, u64::MAX, 64).unwrap();
    let mut rows = t.candidates();
    for i in 0..3 {
        assert_eq!(rows.next(), Some(Err(Error::InvalidSlice(i))))
    }
    assert_eq!(rows.next().unwrap().unwrap().index, 3);
    assert!(Universal::parse(&bytes, 100, 64).is_err());
    assert!(Universal::parse(&bytes, 1000, 3).is_err());
    for n in [0, 64, 65] {
        let b = table(false, true, &vec![(2048, 1); n]);
        assert_eq!(Universal::parse(&b, 2049, 64).is_ok(), n <= 64);
    }
}

#[test]
fn swapped_powerpc_segment_and_section() {
    let mut bytes = Vec::new();
    for n in [0xfeedface_u32, 18, 0x81000009, 2, 1, 124, 0, 1, 124] {
        bytes.extend(n.to_be_bytes())
    }
    bytes.extend(b"__TEXT");
    bytes.resize(52, 0);
    for n in [0x12340000_u32, 4096, 0, 152, 7, 5, 1, 0] {
        bytes.extend(n.to_be_bytes())
    }
    bytes.extend(b"__text");
    bytes.resize(100, 0);
    bytes.extend(b"__TEXT");
    bytes.resize(116, 0);
    for n in [0x12340000_u32, 16, 32, 2, 0, 0, 0, 4, 5] {
        bytes.extend(n.to_be_bytes())
    }
    let image = Image::parse(&bytes).unwrap();
    assert!(image.header().big_endian);
    assert_eq!(image.header().subtype, 0x81000009);
    let cmd = image.commands().next().unwrap().unwrap();
    assert_eq!(cmd.offset(), 28);
    let seg = cmd.segment().unwrap();
    assert_eq!((seg.vmaddr, seg.initprot), (0x12340000, 5));
    let sec = seg.sections().next().unwrap();
    assert_eq!(sec.name, b"__text");
    assert_eq!((sec.offset, sec.reserved2), (32, 5));
    bytes[76..80].copy_from_slice(&u32::MAX.to_be_bytes());
    let bad = Image::parse(&bytes).unwrap();
    assert!(bad.commands().next().unwrap().unwrap().segment().is_err());
}

#[test]
fn thin_prefix_and_command_area_must_agree() {
    for big in [false, true] {
        for wide in [false, true] {
            let word = |x: u32| {
                if big {
                    x.to_be_bytes()
                } else {
                    x.to_le_bytes()
                }
            };
            let mut b = vec![0];
            for x in [if wide { 0xfeedfacf } else { 0xfeedface }, 7, 3, 2, 1, 8, 0] {
                b.extend(word(x))
            }
            if wide {
                b.extend(word(0x1234))
            }
            b.extend(word(0x5432));
            b.extend(word(8));
            let data = &mut b[1..];
            for i in 0..data.len() {
                assert!(Image::parse(&data[..i]).is_err());
            }
            let image = Image::parse(data).unwrap();
            assert_eq!(image.header().reserved, wide.then_some(0x1234));
            assert_eq!(image.commands().next().unwrap().unwrap().kind(), 0x5432);
            let end = data.len();
            data[end - 4..].copy_from_slice(&word(16));
            assert!(Image::parse(data)
                .unwrap()
                .commands()
                .next()
                .unwrap()
                .is_err());
            data[16..20].copy_from_slice(&word(u32::MAX));
            assert!(Image::parse(data).is_err());
        }
    }
}

#[test]
fn ranking_is_stable_and_strict_without_owning_runtime_policy() {
    let b = table(false, false, &[(256, 1), (300, 1), (320, 1)]);
    let t = Universal::parse(&b, 321, 64).unwrap();
    assert_eq!(t.select(|_| Some(0)).unwrap().unwrap().offset, 256);
    assert_eq!(
        t.select(|a| Some(std::cmp::Reverse(a.index)))
            .unwrap()
            .unwrap()
            .offset,
        320
    );
    assert_eq!(
        t.select(|a| (a.index != 0).then_some(1))
            .unwrap()
            .unwrap()
            .offset,
        300
    );
    assert_eq!(t.select(|_| None::<u8>), Ok(None));
    assert_eq!(
        Universal::parse(&b, 320, 64).unwrap().select(|_| Some(0)),
        Err(Error::InvalidSlice(2))
    );
}

#[test]
fn trailing_command_bytes_and_unbounded_symbols_are_rejected() {
    let mut bytes = Vec::new();
    for n in [
        0xfeedface_u32,
        7,
        3,
        2,
        1,
        24,
        0,
        2,
        24,
        52,
        u32::MAX,
        52,
        0,
    ] {
        bytes.extend(n.to_le_bytes());
    }
    let image = Image::parse(&bytes).unwrap();
    let command = image.commands().next().unwrap().unwrap();
    assert_eq!(
        command.visit_symbols(&bytes, |_| panic!("invalid table must not yield a symbol")),
        Err(Error::InvalidSymbols)
    );
    bytes[32..36].copy_from_slice(&8u32.to_le_bytes());
    assert!(matches!(
        Image::parse(&bytes).unwrap().commands().next(),
        Some(Err(Error::InvalidCommands))
    ));
}
