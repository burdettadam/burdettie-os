//! Synthetic thin images exercise the same reader as real LLD fixtures.
use macho_fixtures::chained::{image, BASE, CHAINS, SLOTS};
use macho_parse::fixups::{parse_chained_fixups, read_chained_fixups};
use macho_parse::{extract_fixups, parse, ChainedFixup, FixupModel};

#[test]
fn report_includes_each_pointer_and_combines_signed_import_and_inline_addends() {
    let bytes = image();
    let parsed = parse(&bytes).unwrap();
    let plan = read_chained_fixups(&parsed, &bytes).unwrap().unwrap();
    assert_eq!(plan.imports()[0].name, "_foo");
    assert!(!plan.imports()[0].weak);
    let report = extract_fixups(&parsed, &bytes);
    assert!(matches!(
        report.model,
        FixupModel::Chained { pointer_format: 6 }
    ));
    let (compat, format) = parse_chained_fixups(&bytes, CHAINS as u32, 96);
    assert_eq!(format, 6);
    for list in [report.chained, compat] {
        assert!(matches!(list.as_slice(), [
            ChainedFixup::Rebase {segment_index: 1, page_offset: 0, target: a},
            ChainedFixup::Bind {segment_index: 1, page_offset: 8, ordinal: 0, addend: -4},
            ChainedFixup::Rebase {segment_index: 1, page_offset: 16, target: b}
        ] if *a == BASE + 0x1234 && *b == BASE + 0x1020));
    }
}

#[test]
fn imports_use_each_declared_width_and_weak_flag() {
    for (format, flag, expected) in [(1_u32, 1_u64 << 8, 3), (2, 1 << 8, -2), (3, 1 << 16, -4)] {
        let mut b = image();
        let payload = &mut b[CHAINS..];
        payload[20..24].copy_from_slice(&format.to_le_bytes());
        payload[72..80].copy_from_slice(&(flag | 1).to_le_bytes());
        if format == 2 {
            payload[76..80].copy_from_slice(&(-5_i32).to_le_bytes());
        }
        let plan = read_chained_fixups(&parse(&b).unwrap(), &b)
            .unwrap()
            .unwrap();
        assert!(plan.imports()[0].weak);
        assert!(
            matches!(plan.sites().nth(1).unwrap().unwrap().fixup, ChainedFixup::Bind {addend, ..} if addend == expected)
        );
    }
}

#[test]
fn arm64e_userland_and_absolute_targets_have_distinct_bases() {
    for (format, target, expected) in [
        (1_u16, BASE + 42, BASE + 42),
        (2, BASE + 42, BASE + 42),
        (9, 42, BASE + 42),
        (12, 42, BASE + 42),
    ] {
        let mut b = image();
        if format != 2 {
            b[4..8].copy_from_slice(&0x0100_000c_u32.to_le_bytes());
        }
        b[CHAINS + 46..CHAINS + 48].copy_from_slice(&format.to_le_bytes());
        b[SLOTS..SLOTS + 8].copy_from_slice(&target.to_le_bytes());
        let plan = read_chained_fixups(&parse(&b).unwrap(), &b)
            .unwrap()
            .unwrap();
        assert!(
            matches!(plan.sites().next().unwrap().unwrap().fixup, ChainedFixup::Rebase {target, ..} if target == expected)
        );
    }
}

#[test]
fn reject_truncation_bad_tables_and_invalid_later_sites_without_partial_reports() {
    let bytes = image();
    let parsed = parse(&bytes).unwrap();
    for end in CHAINS..bytes.len() {
        assert!(read_chained_fixups(&parsed, &bytes[..end]).is_err());
    }
    for (at, value) in [
        (0, 1),
        (4, 0xff),
        (16, 3),
        (20, 4),
        (24, 1),
        (28, 0xff),
        (40, 21),
        (46, 13),
        (48, 1),
        (60, 4),
        (62, 9),
        (66, 8),
        (66, 20),
        (67, 0),
    ] {
        let mut b = image();
        b[CHAINS + at] = value;
        assert!(
            read_chained_fixups(&parsed, &b).is_err(),
            "payload byte {at}"
        );
        let report = extract_fixups(&parsed, &b);
        assert!(report.chained.is_empty());
        assert!(matches!(report.model, FixupModel::Chained { .. }));
    }
    let mut b = image();
    b[CHAINS + 88..].fill(b'x');
    assert!(read_chained_fixups(&parsed, &b).is_err());
    let mut b = image();
    b[CHAINS + 80..CHAINS + 88].copy_from_slice(&i64::MAX.to_le_bytes());
    assert!(read_chained_fixups(&parsed, &b).is_err());
}
