use macho_parse::{fat_slice_for_cpu_subtype, parse, parse_auto, parse_auto_with_slice, parse_fat};
use macho_types::{CpuSubtype, CpuType};

#[test]
fn fat64_prefers_plain_arm_but_allows_explicit_arm64e() {
    for little in [false, true] {
        let word = |x: u32| {
            if little {
                x.to_le_bytes()
            } else {
                x.to_be_bytes()
            }
        };
        let mut b = word(0xcafebabf).to_vec();
        b.extend(word(2));
        for (sub, offset) in [(0x80000002, 128u64), (0, 160)] {
            b.extend(word(0x100000c));
            b.extend(word(sub));
            for v in [offset, 32] {
                b.extend(if little {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                })
            }
            b.extend(word(5));
            b.extend(word(0));
        }
        b.resize(128, 0);
        for sub in [0x80000002, 0] {
            for v in [0xfeedfacfu32, 0x100000c, sub, 2, 0, 0, 0, 0] {
                b.extend(v.to_le_bytes())
            }
        }
        assert_eq!(parse_fat(&b).unwrap().arches[1].offset, 160);
        assert_eq!(
            parse_auto(&b, CpuType::Arm64).unwrap().header.cpu_subtype,
            0
        );
        let (parsed, selected) = parse_auto_with_slice(&b, CpuType::Arm64).unwrap();
        assert_eq!(parsed.header.cpu_subtype, 0);
        assert!(std::ptr::eq(selected, &b[160..192]));
        let (_, thin) = parse_auto_with_slice(selected, CpuType::X86_64).unwrap();
        assert!(std::ptr::eq(thin, selected));
        let pac = fat_slice_for_cpu_subtype(&b, CpuType::Arm64, Some(CpuSubtype::Arm64E)).unwrap();
        assert_eq!(parse(pac).unwrap().header.cpu_subtype, 0x80000002);
        b.pop();
        assert!(parse_fat(&b).is_err());
        assert!(parse_auto_with_slice(&b, CpuType::Arm64).is_err());
    }
}

#[test]
fn command_payload_cannot_borrow_bytes_from_its_neighbor() {
    for (kind, field) in [(0x8000001c, 12), (0x8000001c, 8), (0xc, 24), (0x19, 0)] {
        let mut b = Vec::new();
        for v in [0xfeedfaceu32, 7, 3, 2, 2, 20, 0, kind, 12, field, 0x42, 8] {
            b.extend(v.to_le_bytes())
        }
        assert!(parse(&b).is_err());
    }
}

#[test]
fn big_endian_symbol_fields_and_indirect_indices() {
    let mut b = Vec::new();
    for v in [0xfeedfaceu32, 18, 0, 2, 1, 24, 0, 2, 24, 52, 1, 64, 4, 1] {
        b.extend(v.to_be_bytes())
    }
    b.extend([15, 1, 0x12, 0x34]);
    b.extend(0x12345678u32.to_be_bytes());
    b.extend(b"\0_x\0");
    b.extend(0x80000000u32.to_be_bytes());
    let parsed = parse(&b).unwrap();
    assert!(parsed.header.is_swapped());
    let sym = &parsed.symbols.unwrap().symbols[0];
    assert_eq!(
        (&*sym.name, sym.desc, sym.value),
        ("_x", 0x1234, 0x12345678)
    );
    assert_eq!(
        macho_parse::read_indirect_symbol_table(&b, 68, 1),
        [0x80000000]
    );
    assert!(macho_parse::read_indirect_symbol_table(&b, u32::MAX, u32::MAX).is_empty());
}
