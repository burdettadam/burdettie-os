//! Read section relocations from the selected thin image. The target CPU
//! determines the meaning of the four-bit relocation code.
use macho_types::{CpuType, Relocation, RelocationType};
use object::{macho, Endianness, ReadRef};

use crate::ParsedMachO;

/// Relocation entries associated with a specific section.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SectionRelocations {
    pub section: String,
    pub segment: String,
    pub entries: Vec<Relocation>,
}

/// Preserve the best-effort report API. A truncated table contributes no entries.
pub fn parse_relocations(parsed: &ParsedMachO, data: &[u8]) -> Vec<SectionRelocations> {
    let cpu = macho::CpuType(parsed.header.cpu_type.into());
    let endian = if parsed.header.is_swapped() {
        Endianness::Big
    } else {
        Endianness::Little
    };
    parsed
        .sections
        .iter()
        .filter(|s| s.reloff != 0 && s.nreloc != 0)
        .filter_map(|s| {
            let rows = data
                .read_slice_at::<macho::Relocation<Endianness>>(s.reloff.into(), s.nreloc as usize)
                .ok()?;
            let entries = rows
                .iter()
                .map(|row| {
                    if row.r_scattered(endian, cpu) {
                        let info = row.scattered_info(endian);
                        Relocation {
                            address: info.r_address,
                            symbol_index: 0,
                            scattered_value: Some(info.r_value),
                            pc_relative: info.r_pcrel,
                            length: info.r_length,
                            extern_sym: false,
                            reloc_type: kind(cpu, info.r_type),
                        }
                    } else {
                        let info = row.info(endian);
                        Relocation {
                            address: info.r_address,
                            symbol_index: info.r_symbolnum,
                            scattered_value: None,
                            pc_relative: info.r_pcrel,
                            length: info.r_length,
                            extern_sym: info.r_extern,
                            reloc_type: kind(cpu, info.r_type),
                        }
                    }
                })
                .collect();
            Some(SectionRelocations {
                section: s.sectname.clone(),
                segment: s.segname.clone(),
                entries,
            })
        })
        .collect()
}

/// Decode a Mach-O relocation code for an explicit target architecture.
/// Unknown CPUs and unassigned codes preserve the raw number.
pub fn relocation_type(cpu: CpuType, raw: u8) -> RelocationType {
    kind(macho::CpuType(cpu.into()), macho::RelocationType(raw))
}

// Keep object constants private and expose the project's typed report names.
fn kind(cpu: macho::CpuType, code: macho::RelocationType) -> RelocationType {
    use macho::*;
    use macho_types::RelocationType as R;
    match cpu {
        CPU_TYPE_ARM64 | CPU_TYPE_ARM64_32 => match code {
            ARM64_RELOC_UNSIGNED => R::Arm64Unsigned,
            ARM64_RELOC_SUBTRACTOR => R::Arm64Subtractor,
            ARM64_RELOC_BRANCH26 => R::Arm64Branch26,
            ARM64_RELOC_PAGE21 => R::Arm64Page21,
            ARM64_RELOC_PAGEOFF12 => R::Arm64Pageoff12,
            ARM64_RELOC_GOT_LOAD_PAGE21 => R::Arm64GotLoadPage21,
            ARM64_RELOC_GOT_LOAD_PAGEOFF12 => R::Arm64GotLoadPageoff12,
            ARM64_RELOC_POINTER_TO_GOT => R::Arm64PointerToGot,
            ARM64_RELOC_TLVP_LOAD_PAGE21 => R::Arm64TlvpLoadPage21,
            ARM64_RELOC_TLVP_LOAD_PAGEOFF12 => R::Arm64TlvpLoadPageoff12,
            ARM64_RELOC_ADDEND => R::Arm64Addend,
            ARM64_RELOC_AUTHENTICATED_POINTER => R::Arm64AuthenticatedPointer,
            _ => R::Unknown(code.0),
        },
        CPU_TYPE_X86_64 => match code {
            X86_64_RELOC_UNSIGNED => R::X86_64Unsigned,
            X86_64_RELOC_SIGNED => R::X86_64Signed,
            X86_64_RELOC_BRANCH => R::X86_64Branch,
            X86_64_RELOC_GOT_LOAD => R::X86_64GotLoad,
            X86_64_RELOC_GOT => R::X86_64Got,
            X86_64_RELOC_SUBTRACTOR => R::X86_64Subtractor,
            X86_64_RELOC_SIGNED_1 => R::X86_64Signed1,
            X86_64_RELOC_SIGNED_2 => R::X86_64Signed2,
            X86_64_RELOC_SIGNED_4 => R::X86_64Signed4,
            X86_64_RELOC_TLV => R::X86_64Tlv,
            _ => R::Unknown(code.0),
        },
        CPU_TYPE_X86 => match code {
            GENERIC_RELOC_VANILLA => R::Vanilla,
            GENERIC_RELOC_PAIR => R::Pair,
            GENERIC_RELOC_SECTDIFF => R::SectorDiff,
            GENERIC_RELOC_LOCAL_SECTDIFF => R::LocalSectorDiff,
            GENERIC_RELOC_PB_LA_PTR => R::PbLazyPtr,
            GENERIC_RELOC_TLV => R::Tlv,
            _ => R::Unknown(code.0),
        },
        CPU_TYPE_ARM => match code {
            ARM_RELOC_VANILLA => R::Vanilla,
            ARM_RELOC_PAIR => R::Pair,
            ARM_RELOC_SECTDIFF => R::SectorDiff,
            ARM_RELOC_LOCAL_SECTDIFF => R::LocalSectorDiff,
            ARM_RELOC_PB_LA_PTR => R::PbLazyPtr,
            ARM_RELOC_BR24 => R::Branch24,
            ARM_THUMB_RELOC_BR22 => R::ThumbBranch22,
            ARM_THUMB_32BIT_BRANCH => R::ThumbBranch32,
            ARM_RELOC_HALF => R::ArmHalf,
            ARM_RELOC_HALF_SECTDIFF => R::ArmHalfSectorDiff,
            _ => R::Unknown(code.0),
        },
        CPU_TYPE_POWERPC | CPU_TYPE_POWERPC64 => match code {
            PPC_RELOC_VANILLA => R::Vanilla,
            PPC_RELOC_PAIR => R::Pair,
            PPC_RELOC_BR14 => R::Branch14,
            PPC_RELOC_BR24 => R::Branch24,
            PPC_RELOC_HI16 => R::PpcHi16,
            PPC_RELOC_LO16 => R::PpcLo16,
            PPC_RELOC_HA16 => R::PpcHa16,
            PPC_RELOC_LO14 => R::PpcLo14,
            PPC_RELOC_SECTDIFF => R::SectorDiff,
            PPC_RELOC_PB_LA_PTR => R::PbLazyPtr,
            PPC_RELOC_HI16_SECTDIFF => R::PpcHi16SectorDiff,
            PPC_RELOC_LO16_SECTDIFF => R::PpcLo16SectorDiff,
            PPC_RELOC_HA16_SECTDIFF => R::PpcHa16SectorDiff,
            PPC_RELOC_JBSR => R::PpcJbsr,
            PPC_RELOC_LO14_SECTDIFF => R::PpcLo14SectorDiff,
            PPC_RELOC_LOCAL_SECTDIFF => R::LocalSectorDiff,
            _ => R::Unknown(code.0),
        },
        _ => R::Unknown(code.0),
    }
}
