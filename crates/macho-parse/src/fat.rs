//! Fat (universal) Mach-O binary parsing.
//!
//! Fat binaries contain multiple architecture slices, each a complete
//! Mach-O binary. This module parses the fat header and architecture
//! table, and provides helpers to select a slice by CPU type.

use crate::error::ParseError;
pub use burdettie_macho_core::is_fat;
use macho_types::header::{CpuSubtype, CpuType, FatArch, FatBinary, FatHeader};

/// Inspect every row strictly, retaining file order and raw subtypes.
pub fn parse_fat(data: &[u8]) -> Result<FatBinary, ParseError> {
    let table = burdettie_macho_core::Universal::parse(data, data.len() as u64, usize::MAX)?;
    let arches = table
        .candidates()
        .map(|row| {
            row.map(|a| FatArch {
                cpu_type: a.cpu.into(),
                cpu_subtype: a.subtype,
                offset: a.offset,
                size: a.size,
                align: a.align,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(FatBinary {
        header: FatHeader {
            magic: table.magic(),
            nfat_arch: u32::try_from(arches.len())
                .map_err(|_| burdettie_macho_core::Error::TableTooLarge)?,
        },
        arches,
    })
}

/// Returns the byte sub-slice containing the Mach-O for the requested arch.
pub fn fat_slice_for_cpu(data: &[u8], cpu: CpuType) -> Result<&[u8], ParseError> {
    // For Arm64, prefer the non-PAC (Arm64All) subtype over Arm64E.
    let preferred = if cpu == CpuType::Arm64 {
        Some(CpuSubtype::Arm64All)
    } else {
        None
    };
    fat_slice_for_cpu_subtype(data, cpu, preferred)
}

/// Extract the raw slice for a specific CPU type and optional subtype.
///
/// If `preferred_subtype` is `Some`, prefers the matching (type, subtype) pair.
/// Falls back to the first slice matching `cpu` alone.
pub fn fat_slice_for_cpu_subtype(
    data: &[u8],
    cpu: CpuType,
    preferred_subtype: Option<CpuSubtype>,
) -> Result<&[u8], ParseError> {
    let table = burdettie_macho_core::Universal::parse(data, data.len() as u64, usize::MAX)?;
    let subtype =
        |a: burdettie_macho_core::Candidate| CpuSubtype::from_pair(a.cpu.into(), a.subtype);
    let selected = table.select(|a| {
        (a.cpu == u32::from(cpu)).then(|| preferred_subtype.is_some_and(|pref| pref != subtype(a)))
    })?;
    let arch = selected.ok_or_else(|| {
        ParseError::Other(format!(
            "fat binary has no slice for {cpu:?} (available: {:?})",
            table
                .candidates()
                .flatten()
                .map(|a| CpuType::from(a.cpu))
                .collect::<Vec<_>>()
        ))
    })?;
    if subtype(arch) == CpuSubtype::Arm64E && preferred_subtype != Some(CpuSubtype::Arm64E) {
        log::warn!("fat binary: selecting arm64e slice (no plain arm64 available); PAC features may not be fully supported");
    }
    Ok(arch.data(data)?)
}

/// Parse a Mach-O binary, auto-detecting fat format and selecting the given CPU.
///
/// If the data is a fat binary, extracts the slice for `preferred_cpu` and parses it.
/// If the data is a thin Mach-O, parses it directly (ignoring `preferred_cpu`).
pub fn parse_auto(data: &[u8], preferred_cpu: CpuType) -> Result<crate::ParsedMachO, ParseError> {
    parse_auto_with_slice(data, preferred_cpu).map(|(parsed, _)| parsed)
}

/// Parse once and borrow the exact thin bytes used by the parser. Resolve
/// file offsets against this slice, never against the outer FAT container.
/// As in `parse_auto`, the preference applies only to universal files.
pub fn parse_auto_with_slice(
    data: &[u8],
    preferred_cpu: CpuType,
) -> Result<(crate::ParsedMachO, &[u8]), ParseError> {
    let selected = if is_fat(data) {
        fat_slice_for_cpu(data, preferred_cpu)?
    } else {
        data
    };
    Ok((crate::parse(selected)?, selected))
}
