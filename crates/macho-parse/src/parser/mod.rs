mod reader;
use reader::Reader;

use serde::{Deserialize, Serialize};

use crate::ParseError;
use macho_types::*;

use macho_types::load_command::{LoadCommandPayload, LoadCommandType};

/// Fully parsed Mach-O binary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedMachO {
    pub header: MachHeader,
    pub commands: Vec<LoadCommand>,
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    pub dylibs: Vec<DylibRef>,
    pub rpaths: Vec<String>,
    pub entry: Option<EntryPoint>,
    pub symbols: Option<SymbolTable>,
    pub uuid: Option<[u8; 16]>,
    /// Parsed code signature from LC_CODE_SIGNATURE (if present).
    pub code_signature: Option<CodeSignature>,
}

/// Parse a Mach-O binary from a byte slice.
pub fn parse(data: &[u8]) -> Result<ParsedMachO, ParseError> {
    let image = burdettie_macho_core::Image::parse(data)?;
    let h = image.header();
    let header = MachHeader {
        magic: h.magic,
        cpu_type: h.cpu.into(),
        cpu_subtype: h.subtype,
        file_type: h.file_type.into(),
        num_commands: h.count,
        size_of_commands: h.command_bytes,
        flags: macho_types::header::MachFlags::from_bits_truncate(h.flags),
        reserved: h.reserved,
    };

    let mut commands = Vec::new();
    let mut segments = Vec::new();
    let mut sections_all = Vec::new();
    let mut dylibs = Vec::new();
    let mut rpaths = Vec::new();
    let mut entry = None;
    let mut uuid = None;
    let mut symbols = None;
    let mut cs_off_size: Option<(u32, u32)> = None;

    for command in image.commands() {
        let command = command?;
        let cmd_type = LoadCommandType::from(command.kind());
        let payload_end = command.bytes().len();
        let cmd_size = command.size();
        let mut r = Reader::new(command.bytes(), h.big_endian);
        r.pos = 8;
        let payload = match cmd_type {
            LoadCommandType::Segment64 | LoadCommandType::Segment => {
                let seg = reader::segment(&command.segment()?)?;
                sections_all.extend_from_slice(&seg.sections);
                segments.push(seg.clone());
                LoadCommandPayload::Segment(seg)
            }
            LoadCommandType::Symtab => {
                let sym_off = r.read_u32()?;
                let nsyms = r.read_u32()?;
                let str_off = r.read_u32()?;
                let str_size = r.read_u32()?;

                let mut entries = Vec::new();
                command.visit_symbols(data, |sym| {
                    entries.push(Symbol {
                        name: String::from_utf8_lossy(sym.name.unwrap_or_default()).into_owned(),
                        sym_type: SymbolType::from_ntype(sym.kind),
                        section_index: sym.section,
                        desc: sym.desc,
                        value: sym.value,
                    })
                })?;
                symbols = Some(SymbolTable { symbols: entries });

                LoadCommandPayload::Symtab {
                    sym_off,
                    nsyms,
                    str_off,
                    str_size,
                }
            }
            LoadCommandType::LoadDylib
            | LoadCommandType::IdDylib
            | LoadCommandType::LoadWeakDylib
            | LoadCommandType::ReexportDylib
            | LoadCommandType::LazyLoadDylib
            | LoadCommandType::LoadUpwardDylib => {
                let dref = r.read_dylib_ref()?;
                // All dylib-loading commands contribute to the ordinal table
                // (LC_ID_DYLIB does not — it identifies this dylib itself).
                match cmd_type {
                    LoadCommandType::LoadDylib
                    | LoadCommandType::LoadWeakDylib
                    | LoadCommandType::ReexportDylib
                    | LoadCommandType::LazyLoadDylib
                    | LoadCommandType::LoadUpwardDylib => {
                        dylibs.push(dref.clone());
                    }
                    _ => {}
                }
                match cmd_type {
                    LoadCommandType::LoadDylib => LoadCommandPayload::LoadDylib(dref),
                    LoadCommandType::LoadWeakDylib => LoadCommandPayload::LoadWeakDylib(dref),
                    LoadCommandType::ReexportDylib => LoadCommandPayload::ReexportDylib(dref),
                    LoadCommandType::LazyLoadDylib => LoadCommandPayload::LazyLoadDylib(dref),
                    LoadCommandType::LoadUpwardDylib => LoadCommandPayload::LoadUpwardDylib(dref),
                    _ => LoadCommandPayload::IdDylib(dref),
                }
            }
            LoadCommandType::LoadDylinker => {
                let name = r.read_lc_string()?;
                LoadCommandPayload::LoadDylinker { name }
            }
            LoadCommandType::Rpath => {
                let path = r.read_lc_string()?;
                rpaths.push(path.clone());
                LoadCommandPayload::Rpath { path }
            }
            LoadCommandType::Main => {
                let entry_offset = r.read_u64()?;
                let stack_size = r.read_u64()?;
                entry = Some(EntryPoint::Main {
                    entry_offset,
                    stack_size,
                });
                LoadCommandPayload::Main {
                    entry_offset,
                    stack_size,
                }
            }
            LoadCommandType::Uuid => {
                let mut bytes = [0u8; 16];
                bytes.copy_from_slice(r.read_bytes(16)?);
                uuid = Some(bytes);
                LoadCommandPayload::Uuid { uuid: bytes }
            }
            LoadCommandType::BuildVersion => {
                let platform = r.read_u32()?;
                let minos = r.read_u32()?;
                let sdk = r.read_u32()?;
                let ntools = r.read_u32()?;
                LoadCommandPayload::BuildVersion {
                    platform,
                    minos,
                    sdk,
                    ntools,
                }
            }
            LoadCommandType::DyldInfo | LoadCommandType::DyldInfoOnly => {
                let rebase_off = r.read_u32()?;
                let rebase_size = r.read_u32()?;
                let bind_off = r.read_u32()?;
                let bind_size = r.read_u32()?;
                let weak_bind_off = r.read_u32()?;
                let weak_bind_size = r.read_u32()?;
                let lazy_bind_off = r.read_u32()?;
                let lazy_bind_size = r.read_u32()?;
                let export_off = r.read_u32()?;
                let export_size = r.read_u32()?;
                LoadCommandPayload::DyldInfo {
                    rebase_off,
                    rebase_size,
                    bind_off,
                    bind_size,
                    weak_bind_off,
                    weak_bind_size,
                    lazy_bind_off,
                    lazy_bind_size,
                    export_off,
                    export_size,
                }
            }
            LoadCommandType::CodeSignature
            | LoadCommandType::SegmentSplitInfo
            | LoadCommandType::FunctionStarts
            | LoadCommandType::DataInCode
            | LoadCommandType::DyldExportsTrie
            | LoadCommandType::DyldChainedFixups => {
                let data_off = r.read_u32()?;
                let data_size = r.read_u32()?;
                if cmd_type == LoadCommandType::CodeSignature {
                    cs_off_size = Some((data_off, data_size));
                }
                LoadCommandPayload::LinkEdit {
                    data_off,
                    data_size,
                }
            }
            LoadCommandType::EncryptionInfo | LoadCommandType::EncryptionInfo64 => {
                let crypt_off = r.read_u32()?;
                let crypt_size = r.read_u32()?;
                let crypt_id = r.read_u32()?;
                // EncryptionInfo64 has an extra u32 pad field
                if cmd_type == LoadCommandType::EncryptionInfo64 {
                    let _pad = r.read_u32()?;
                }
                LoadCommandPayload::EncryptionInfo {
                    crypt_off,
                    crypt_size,
                    crypt_id,
                }
            }
            LoadCommandType::UnixThread => {
                // Darwin thread-state flavors describe CPU-specific layouts.
                // Both ARM64 and x86_64 have 64-bit headers but different PC
                // offsets; header width alone cannot select the register.
                let flavor = r.read_u32()?;
                let count = r.read_u32()?;
                let state_bytes = usize::try_from(count)
                    .ok()
                    .and_then(|count| count.checked_mul(4))
                    .ok_or_else(|| {
                        ParseError::Other("thread state length overflows the host size".into())
                    })?;
                let available = payload_end.saturating_sub(r.pos);
                if state_bytes > available {
                    return Err(ParseError::UnexpectedEof {
                        offset: r.pos,
                        needed: state_bytes,
                        available,
                    });
                }
                let state_start = r.pos;
                let state = r.read_bytes(state_bytes)?;
                let (pc_offset, width) = match (header.cpu_type, flavor) {
                    (CpuType::Arm64, 6) => (256, 8),  // ARM_THREAD_STATE64
                    (CpuType::X86_64, 4) => (128, 8), // x86_THREAD_STATE64
                    (CpuType::X86, 1) => (40, 4),     // x86_THREAD_STATE32
                    (CpuType::Arm, 1) => (60, 4),     // ARM_THREAD_STATE
                    _ => {
                        return Err(ParseError::Other(format!(
                            "unsupported thread state flavor {flavor} for {:?}",
                            header.cpu_type
                        )))
                    }
                };
                let Some(pc) = state.get(pc_offset..pc_offset + width) else {
                    return Err(ParseError::UnexpectedEof {
                        offset: state_start + pc_offset,
                        needed: width,
                        available: state.len().saturating_sub(pc_offset),
                    });
                };
                let mut pc = Reader::new(pc, h.big_endian);
                let entry_address = if width == 8 {
                    pc.read_u64()?
                } else {
                    u64::from(pc.read_u32()?)
                };
                entry = Some(EntryPoint::UnixThread { entry_address });
                LoadCommandPayload::UnixThread { entry_address }
            }
            LoadCommandType::VersionMinMacOS
            | LoadCommandType::VersionMinIOS
            | LoadCommandType::VersionMinTvOS
            | LoadCommandType::VersionMinWatchOS => {
                let version = r.read_u32()?;
                let sdk = r.read_u32()?;
                LoadCommandPayload::VersionMin { version, sdk }
            }
            LoadCommandType::DyldEnvironment => {
                let name = r.read_lc_string()?;
                LoadCommandPayload::DyldEnvironment { name }
            }
            LoadCommandType::SourceVersion => {
                let version = r.read_u64()?;
                LoadCommandPayload::SourceVersion { version }
            }
            LoadCommandType::Dysymtab => {
                let ilocalsym = r.read_u32()?;
                let nlocalsym = r.read_u32()?;
                let iextdefsym = r.read_u32()?;
                let nextdefsym = r.read_u32()?;
                let iundefsym = r.read_u32()?;
                let nundefsym = r.read_u32()?;
                let _tocoff = r.read_u32()?;
                let _ntoc = r.read_u32()?;
                let _modtaboff = r.read_u32()?;
                let _nmodtab = r.read_u32()?;
                let _extrefsymoff = r.read_u32()?;
                let _nextrefsyms = r.read_u32()?;
                let indirectsymoff = r.read_u32()?;
                let nindirectsyms = r.read_u32()?;
                let _extreloff = r.read_u32()?;
                let _nextrel = r.read_u32()?;
                let _locreloff = r.read_u32()?;
                let _nlocrel = r.read_u32()?;
                LoadCommandPayload::Dysymtab {
                    ilocalsym,
                    nlocalsym,
                    iextdefsym,
                    nextdefsym,
                    iundefsym,
                    nundefsym,
                    indirectsymoff,
                    nindirectsyms,
                }
            }
            _ => {
                let remaining = payload_end.saturating_sub(r.pos);
                let raw = r.read_bytes(remaining)?.to_vec();
                LoadCommandPayload::Unknown(raw)
            }
        };

        commands.push(LoadCommand {
            cmd: cmd_type,
            cmd_size,
            payload,
        });
    }

    // Parse code signature if LC_CODE_SIGNATURE was found
    let code_signature = if let Some((cs_off, cs_size)) = cs_off_size {
        let cs_start = cs_off as usize;
        if let Some(cs_end) = cs_start
            .checked_add(cs_size as usize)
            .filter(|&n| n <= data.len())
        {
            match crate::codesig::parse_code_signature(&data[cs_start..cs_end]) {
                Ok(cs) => Some(cs),
                Err(e) => {
                    log::warn!("code signature parse failed: {e}");
                    None
                }
            }
        } else {
            None
        }
    } else {
        None
    };

    Ok(ParsedMachO {
        header,
        commands,
        segments,
        sections: sections_all,
        dylibs,
        rpaths,
        entry,
        symbols,
        uuid,
        code_signature,
    })
}
