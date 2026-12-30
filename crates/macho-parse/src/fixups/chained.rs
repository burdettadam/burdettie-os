//! Decode immutable thin-image bytes, independently of host memory and dyld policy.
use std::borrow::Cow;

use macho_types::load_command::{LoadCommandPayload, LoadCommandType};
use object::macho;
use object::read::macho::{DyldChainedFixupIterator, DyldChainedFixups, Fixup};
use object::LittleEndian as LE;

use super::ChainedFixup;
use crate::{bytes_at, ParseError, ParsedMachO};

/// One entry in the import table. Ordinals in a bind index this table.
#[derive(Debug)]
pub struct ChainedImport<'a> {
    pub name: Cow<'a, str>,
    /// Library ordinal, including negative special dylibs. This is distinct
    /// from a pointer's zero-based index into the imports table.
    pub dylib_ordinal: i64,
    pub weak: bool,
    pub addend: i64,
}

/// Pointer metadata passed through to the executor's existing ARM64e policy.
#[derive(Debug, Clone, Copy)]
pub struct ChainedAuth {
    pub key: u8,
    pub diversity: u16,
    pub addr_diversity: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ChainedSite {
    pub fixup: ChainedFixup,
    pub auth: Option<ChainedAuth>,
}

/// A replayable, validated view of the immutable image. Working storage
/// scales with imports and affected segments, independently of pointer count.
#[derive(Debug)]
pub struct ChainedPlan<'a> {
    imports: Vec<ChainedImport<'a>>,
    segments: Vec<SegmentChains<'a>>,
    base: u64,
    site_count: usize,
    pub pointer_format: u16,
}

#[derive(Debug)]
struct SegmentChains<'a> {
    index: usize,
    iter: DyldChainedFixupIterator<'a, LE>,
}

impl ChainedPlan<'_> {
    pub fn imports(&self) -> &[ChainedImport<'_>] {
        &self.imports
    }

    /// Exact number of validated slots, without replaying the chains.
    pub fn site_count(&self) -> usize {
        self.site_count
    }

    pub fn segment_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.segments.iter().map(|segment| segment.index)
    }

    /// Replay already checked chains from the original bytes. This never reads
    /// a pointer from a writable mapping. Only owned reports collect the sites.
    pub fn sites(&self) -> impl Iterator<Item = Result<ChainedSite, ParseError>> + '_ {
        self.segments.iter().flat_map(move |segment| {
            let segment_index = segment.index;
            segment.iter.map(move |pair| {
                let (offset, pointer) = pair.map_err(invalid)?;
                let page_offset = u32::try_from(offset).map_err(invalid)?;
                let (fixup, auth) = match pointer {
                    Fixup::Rebase(rebase) => (
                        ChainedFixup::Rebase {
                            segment_index,
                            page_offset,
                            target: self.base.wrapping_add(rebase.target_offset),
                        },
                        rebase.auth,
                    ),
                    Fixup::Bind(bind) => {
                        let addend = bind_addend(&self.imports, bind.ordinal, bind.addend)?;
                        (
                            ChainedFixup::Bind {
                                segment_index,
                                page_offset,
                                ordinal: bind.ordinal,
                                addend,
                            },
                            bind.auth,
                        )
                    }
                    _ => return Err(invalid("unsupported pointer kind")),
                };
                Ok(ChainedSite {
                    fixup,
                    auth: auth.map(|a| ChainedAuth {
                        key: a.key as u8,
                        diversity: a.diversity,
                        addr_diversity: a.addr_div,
                    }),
                })
            })
        })
    }

    pub(super) fn report(&self) -> Result<(Vec<ChainedFixup>, u16), ParseError> {
        let fixups = self
            .sites()
            .map(|site| site.map(|s| s.fixup))
            .collect::<Result<_, _>>()?;
        Ok((fixups, self.pointer_format))
    }
}

fn invalid(reason: impl std::fmt::Display) -> ParseError {
    ParseError::Other(format!("chained fixups: {reason}"))
}

/// Return `None` only when no chained-fixups command exists. Offsets are
/// relative to the selected thin image, including when it came from a FAT file.
pub fn read_chained_fixups<'a>(
    parsed: &ParsedMachO,
    data: &'a [u8],
) -> Result<Option<ChainedPlan<'a>>, ParseError> {
    payload(parsed, data)?
        .map(|chains| decode(parsed, data, &chains))
        .transpose()
}

/// Read the imports needed by a two-level binding report, without walking
/// pointer chains or requiring a symbol table. Execution uses the full plan.
pub fn read_chained_imports<'a>(
    parsed: &ParsedMachO,
    data: &'a [u8],
) -> Result<Option<Vec<ChainedImport<'a>>>, ParseError> {
    payload(parsed, data)?.as_ref().map(imports).transpose()
}

fn payload<'a>(
    parsed: &ParsedMachO,
    data: &'a [u8],
) -> Result<Option<DyldChainedFixups<'a, LE>>, ParseError> {
    let mut commands = parsed
        .commands
        .iter()
        .filter(|c| c.cmd == LoadCommandType::DyldChainedFixups);
    let Some(command) = commands.next() else {
        return Ok(None);
    };
    let LoadCommandPayload::LinkEdit {
        data_off,
        data_size,
    } = command.payload
    else {
        return Err(invalid("missing linkedit range"));
    };
    if commands.next().is_some() {
        return Err(invalid("duplicate command"));
    }
    table(parsed, data, data_off, data_size).map(Some)
}

/// Compatibility entry point for callers with a thin image and explicit range.
/// Use [read_chained_fixups] to distinguish malformed data from an empty table.
pub fn parse_chained_fixups(data: &[u8], off: u32, size: u32) -> (Vec<ChainedFixup>, u16) {
    crate::parse(data)
        .and_then(|parsed| {
            let chains = table(&parsed, data, off, size)?;
            decode(&parsed, data, &chains)
        })
        .and_then(|plan| plan.report())
        .unwrap_or_default()
}

fn table<'a>(
    parsed: &ParsedMachO,
    data: &'a [u8],
    off: u32,
    size: u32,
) -> Result<DyldChainedFixups<'a, LE>, ParseError> {
    if parsed.header.is_swapped() || !parsed.header.is_64bit() {
        return Err(invalid("expected a little-endian 64-bit image"));
    }
    let payload =
        bytes_at(data, off.into(), size.into()).ok_or_else(|| invalid("linkedit range"))?;
    DyldChainedFixups::parse(LE, payload).map_err(invalid)
}

fn imports<'a>(chains: &DyldChainedFixups<'a, LE>) -> Result<Vec<ChainedImport<'a>>, ParseError> {
    let h = chains.header();
    // Upstream bounds imports by the entire payload. Also require complete
    // entries before the string pool, without reserving an unchecked count.
    let count = h.imports_count.get(LE);
    if count != 0 {
        if (h.imports_offset.get(LE) as usize) < std::mem::size_of_val(h) {
            return Err(invalid("import table overlaps header"));
        }
        let width = match h.imports_format.get(LE) {
            macho::DYLD_CHAINED_IMPORT => 4,
            macho::DYLD_CHAINED_IMPORT_ADDEND => 8,
            macho::DYLD_CHAINED_IMPORT_ADDEND64 => 16,
            _ => return Err(invalid("unsupported import format")),
        };
        let available = h
            .symbols_offset
            .get(LE)
            .checked_sub(h.imports_offset.get(LE));
        if available.is_none_or(|len| len / width < count) {
            return Err(invalid("import table overlaps string pool"));
        }
    }
    let mut imports = Vec::new();
    for entry in chains.imports(LE).map_err(invalid)? {
        let entry = entry.map_err(invalid)?;
        imports.push(ChainedImport {
            name: String::from_utf8_lossy(entry.name),
            dylib_ordinal: entry.dylib.0.into(),
            weak: entry.weak_import,
            addend: entry.addend,
        });
    }
    Ok(imports)
}

fn decode<'a>(
    parsed: &ParsedMachO,
    data: &'a [u8],
    chains: &DyldChainedFixups<'a, LE>,
) -> Result<ChainedPlan<'a>, ParseError> {
    let h = chains.header();
    if (h.starts_offset.get(LE) as usize) < std::mem::size_of_val(h) {
        return Err(invalid("segment table overlaps header"));
    }
    let imports = imports(chains)?;
    let base = parsed
        .segments
        .iter()
        .find(|s| s.name != "__PAGEZERO" && s.fileoff == 0 && s.filesize != 0)
        .map_or(0, |s| s.vmaddr);
    let mut pointer_format = 0;
    let mut site_count = 0usize;
    let mut segments = Vec::new();
    for row in chains.segments(LE).map_err(invalid)? {
        let row = row.map_err(invalid)?;
        let segment_index = row.index() as usize;
        let segment = parsed
            .segments
            .get(segment_index)
            .ok_or_else(|| invalid("segment index"))?;
        let header = row.header();
        let format = header.pointer_format.get(LE);
        match format {
            macho::DYLD_CHAINED_PTR_64 | macho::DYLD_CHAINED_PTR_64_OFFSET => {}
            macho::DYLD_CHAINED_PTR_ARM64E
            | macho::DYLD_CHAINED_PTR_ARM64E_USERLAND
            | macho::DYLD_CHAINED_PTR_ARM64E_USERLAND24
                if parsed.header.cpu_type == macho_types::CpuType::Arm64 => {}
            _ => return Err(invalid("unsupported userland pointer format")),
        }
        pointer_format = format.0;
        let page_size = u64::from(header.page_size.get(LE));
        if !matches!(page_size, 4096 | 16384)
            || u64::from(header.page_count.get(LE)) > segment.vmsize.div_ceil(page_size)
            || segment.name == "__PAGEZERO"
            || segment.vmaddr.checked_sub(base) != Some(header.segment_offset.get(LE))
            || segment.filesize > segment.vmsize
        {
            return Err(invalid("inconsistent segment or page geometry"));
        }
        let bytes = bytes_at(data, segment.fileoff, segment.filesize)
            .ok_or_else(|| invalid("segment file range"))?;
        let mut end = 0;
        let extent = page_size * u64::from(header.page_count.get(LE));
        let iter = row.fixups(LE, base, bytes);
        // The upstream iterator is Copy. Check the entire input before exposing
        // any sites, then keep just the initial cursor for replay.
        for pair in iter {
            let (offset, pointer) = pair.map_err(invalid)?;
            if offset < end || offset + 8 > extent || offset % page_size > page_size - 8 {
                return Err(invalid("overlapping or out-of-page pointer"));
            }
            end = offset + 8;
            site_count = site_count
                .checked_add(1)
                .ok_or_else(|| invalid("site count"))?;
            match pointer {
                Fixup::Bind(bind) => {
                    bind_addend(&imports, bind.ordinal, bind.addend)?;
                }
                Fixup::Rebase(_) => {}
                _ => return Err(invalid("unsupported pointer kind")),
            }
        }
        segments.push(SegmentChains {
            index: segment_index,
            iter,
        });
    }
    Ok(ChainedPlan {
        imports,
        segments,
        base,
        site_count,
        pointer_format,
    })
}

fn bind_addend(
    imports: &[ChainedImport<'_>],
    ordinal: u32,
    inline: i32,
) -> Result<i64, ParseError> {
    let import = imports
        .get(ordinal as usize)
        .ok_or_else(|| invalid("import ordinal"))?;
    import
        .addend
        .checked_add(i64::from(inline))
        .ok_or_else(|| invalid("bind addend overflow"))
}
