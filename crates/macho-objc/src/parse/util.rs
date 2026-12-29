//! Pointer resolution and string utilities.

use macho_parse::{vmaddr_to_file_offset, ParsedMachO};

pub(super) fn file_offset_to_vmaddr(parsed: &ParsedMachO, file_offset: u64) -> u64 {
    for seg in &parsed.segments {
        if seg.fileoff == 0 && seg.filesize == 0 {
            continue;
        }
        if file_offset >= seg.fileoff && file_offset < seg.fileoff + seg.filesize {
            return seg.vmaddr + (file_offset - seg.fileoff);
        }
    }
    file_offset
}

/// Preserve the image-relative interpretation when it resolves to file data.
/// A PTR_64 target can already be an unslid address, as on x86-64 with LLD.
/// Only accept that fallback if the image itself backs the target.
fn resolve_target(parsed: &ParsedMachO, raw: u64) -> Option<(u64, Option<usize>)> {
    let target = raw & 0xFF_FFFF_FFFF;
    let base = parsed
        .segments
        .iter()
        .find(|s| s.name == "__TEXT")
        .map_or(0, |s| s.vmaddr);
    let relative = base.checked_add(target)?;
    if let Some(off) = vmaddr_to_file_offset(parsed, relative) {
        return Some((relative, Some(off)));
    }
    if let Some(off) = vmaddr_to_file_offset(parsed, target) {
        return Some((target, Some(off)));
    }
    // Keep the previous raw file-offset fallback for incomplete segment maps.
    Some((relative, usize::try_from(target).ok()))
}

pub(super) fn resolve_to_vmaddr(parsed: &ParsedMachO, raw: u64) -> u64 {
    resolve_target(parsed, raw).map_or(0, |(address, _)| address)
}

pub(super) fn resolve_on_disk_pointer(
    parsed: &ParsedMachO,
    data: &[u8],
    raw: u64,
) -> Option<usize> {
    resolve_target(parsed, raw)?
        .1
        .filter(|&off| off < data.len())
}

pub fn read_cstring(data: &[u8], offset: usize) -> Option<String> {
    if offset >= data.len() {
        return None;
    }
    let end = data[offset..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| offset + p)
        .unwrap_or(data.len());
    let s = std::str::from_utf8(&data[offset..end]).ok()?;
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}
