//! Independent MH_OBJECT records. No compiler, SDK or installed fixtures.
use macho_parse::{parse, parse_relocations, relocations::relocation_type};
use macho_types::{CpuType, RelocationType as R};

fn object(cpu: u32, big: bool, entries: &[[u32; 2]]) -> Vec<u8> {
    let wide = cpu & 0x0100_0000 != 0;
    let (magic, cmd, size, file) = if wide {
        (0xfeed_facf, 0x19, 152, 184)
    } else {
        (0xfeed_face, 1, 124, 152)
    };
    let word = |n: u32| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut b = Vec::new();
    let words = |out: &mut Vec<u8>, values: &[u32]| {
        out.extend(values.iter().copied().flat_map(word));
    };
    words(&mut b, &[magic, cpu, 0, 1, 1, size, 0]);
    if wide {
        words(&mut b, &[0]);
    }
    words(&mut b, &[cmd, size, 0, 0, 0, 0]);
    if wide {
        words(&mut b, &[0, 0, 16, 0, file, 0, 16, 0]);
    } else {
        words(&mut b, &[0, 16, file, 16]);
    }
    words(&mut b, &[7, 5, 1, 0]);
    for name in [b"__text", b"__TEXT"] {
        b.extend(name);
        b.extend([0; 10]);
    }
    if wide {
        words(&mut b, &[0, 0, 16, 0]);
    } else {
        words(&mut b, &[0, 16]);
    }
    // Deliberately unaligned table. The object reader must tolerate this.
    words(&mut b, &[file, 2, file + 17, entries.len() as u32, 0, 0, 0]);
    if wide {
        words(&mut b, &[0]);
    }
    assert_eq!(b.len(), file as usize);
    b.extend([0; 17]);
    for entry in entries {
        words(&mut b, entry);
    }
    b
}

#[test]
fn arm64_got_pair_has_ordered_target_specific_types() {
    let b = object(0x0100_000c, false, &[[4, 0x6c00_0006], [0, 0x5d00_0006]]);
    let parsed = parse(&b).unwrap();
    let sections = parse_relocations(&parsed, &b);
    assert_eq!(sections.len(), 1);
    let section = &sections[0];
    assert_eq!((&*section.segment, &*section.section), ("__TEXT", "__text"));
    let [lo, hi] = &section.entries[..] else {
        panic!("expected two GOT entries")
    };
    assert_eq!(
        (lo.address, lo.reloc_type, lo.pc_relative),
        (4, R::Arm64GotLoadPageoff12, false)
    );
    assert_eq!(
        (hi.address, hi.reloc_type, hi.pc_relative),
        (0, R::Arm64GotLoadPage21, true)
    );
    assert_eq!((lo.symbol_index, lo.length, lo.extern_sym), (6, 2, true));
    assert_eq!(lo.scattered_value, None);
    assert!(parse_relocations(&parsed, &b[..b.len() - 1]).is_empty());
}

#[test]
fn relocation_codes_are_cpu_local() {
    for (cpu, expected) in [
        (CpuType::Arm64, R::Arm64GotLoadPage21),
        (CpuType::Arm, R::Branch24),
        (CpuType::X86_64, R::X86_64Subtractor),
        (CpuType::X86, R::Tlv),
        (CpuType::Unknown(18), R::PpcLo16),
        (CpuType::Unknown(0x0100_0012), R::PpcLo16),
        (CpuType::Unknown(0x0200_000c), R::Arm64GotLoadPage21),
        (CpuType::Unknown(0xffff), R::Unknown(5)),
    ] {
        assert_eq!(relocation_type(cpu, 5), expected);
    }
    for (raw, expected) in [
        R::Arm64Unsigned,
        R::Arm64Subtractor,
        R::Arm64Branch26,
        R::Arm64Page21,
        R::Arm64Pageoff12,
        R::Arm64GotLoadPage21,
        R::Arm64GotLoadPageoff12,
        R::Arm64PointerToGot,
        R::Arm64TlvpLoadPage21,
        R::Arm64TlvpLoadPageoff12,
        R::Arm64Addend,
        R::Arm64AuthenticatedPointer,
        R::Unknown(12),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(relocation_type(CpuType::Arm64, raw as u8), expected);
    }
}

#[test]
fn powerpc_reads_big_endian_fields_and_scattered_values() {
    let b = object(18, true, &[[4, 0x1234_56d3], [0xe800_0008, 0xcafe_1234]]);
    let sections = parse_relocations(&parse(&b).unwrap(), &b);
    let [branch, diff] = &sections[0].entries[..] else {
        panic!("expected two PPC entries")
    };
    assert_eq!(branch.reloc_type, R::Branch24);
    assert_eq!((branch.symbol_index, branch.length), (0x123456, 2));
    assert!(branch.pc_relative && branch.extern_sym);
    assert_eq!(diff.reloc_type, R::SectorDiff);
    assert_eq!((diff.address, diff.length, diff.symbol_index), (8, 2, 0));
    assert!(diff.pc_relative && !diff.extern_sym);
    assert_eq!(diff.scattered_value, Some(0xcafe_1234));
}

#[test]
fn high_bit_on_x86_64_remains_part_of_the_address() {
    let b = object(0x0100_0007, false, &[[0xffff_fff8, 0x2d00_0003]]);
    let sections = parse_relocations(&parse(&b).unwrap(), &b);
    let entry = &sections[0].entries[0];
    assert_eq!(entry.reloc_type, R::X86_64Branch);
    assert_eq!(entry.scattered_value, None);
    assert_eq!((entry.address, entry.symbol_index), (0xffff_fff8, 3));
}
