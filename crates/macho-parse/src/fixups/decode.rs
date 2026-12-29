//! Opcode decoders for classic (rebase/bind) fixups.

use super::{
    read_cstring, read_sleb128, read_uleb128, BindEntry, RebaseEntry, BIND_IMMEDIATE_MASK,
    BIND_OPCODE_ADD_ADDR_ULEB, BIND_OPCODE_DONE, BIND_OPCODE_DO_BIND,
    BIND_OPCODE_DO_BIND_ADD_ADDR_IMM_SCALED, BIND_OPCODE_DO_BIND_ADD_ADDR_ULEB,
    BIND_OPCODE_DO_BIND_ULEB_TIMES_SKIPPING_ULEB, BIND_OPCODE_MASK, BIND_OPCODE_SET_ADDEND_SLEB,
    BIND_OPCODE_SET_DYLIB_ORDINAL_IMM, BIND_OPCODE_SET_DYLIB_ORDINAL_ULEB,
    BIND_OPCODE_SET_DYLIB_SPECIAL_IMM, BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB,
    BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM, BIND_OPCODE_SET_TYPE_IMM, BIND_TYPE_POINTER,
    REBASE_IMMEDIATE_MASK, REBASE_OPCODE_ADD_ADDR_IMM_SCALED, REBASE_OPCODE_ADD_ADDR_ULEB,
    REBASE_OPCODE_DONE, REBASE_OPCODE_DO_REBASE_ADD_ADDR_ULEB, REBASE_OPCODE_DO_REBASE_IMM_TIMES,
    REBASE_OPCODE_DO_REBASE_ULEB_TIMES, REBASE_OPCODE_DO_REBASE_ULEB_TIMES_SKIPPING_ULEB,
    REBASE_OPCODE_MASK, REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB, REBASE_OPCODE_SET_TYPE_IMM,
    REBASE_TYPE_POINTER,
};

// ── Classic rebase opcode decoder ──────────────────────────────────

/// Parse the rebase opcode stream from LC_DYLD_INFO(_ONLY).
pub fn parse_rebases(data: &[u8], rebase_off: u32, rebase_size: u32) -> Vec<RebaseEntry> {
    if rebase_size == 0 {
        return Vec::new();
    }
    let start = rebase_off as usize;
    let end = start + rebase_size as usize;
    if end > data.len() {
        return Vec::new();
    }

    let stream = &data[start..end];
    let mut pos = 0usize;
    let mut entries = Vec::new();
    let mut seg_index: usize = 0;
    let mut seg_offset: u64 = 0;
    let mut rebase_type: u8 = REBASE_TYPE_POINTER;
    let pointer_size: u64 = 8;

    while pos < stream.len() {
        let byte = stream[pos];
        pos += 1;
        let opcode = byte & REBASE_OPCODE_MASK;
        let immediate = byte & REBASE_IMMEDIATE_MASK;

        match opcode {
            REBASE_OPCODE_DONE => break,
            REBASE_OPCODE_SET_TYPE_IMM => {
                rebase_type = immediate;
            }
            REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB => {
                seg_index = immediate as usize;
                seg_offset = read_uleb128(stream, &mut pos);
            }
            REBASE_OPCODE_ADD_ADDR_ULEB => {
                seg_offset = seg_offset.wrapping_add(read_uleb128(stream, &mut pos));
            }
            REBASE_OPCODE_ADD_ADDR_IMM_SCALED => {
                seg_offset = seg_offset.wrapping_add(u64::from(immediate) * pointer_size);
            }
            REBASE_OPCODE_DO_REBASE_IMM_TIMES => {
                for _ in 0..immediate {
                    entries.push(RebaseEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        rebase_type,
                    });
                    seg_offset = seg_offset.wrapping_add(pointer_size);
                }
            }
            REBASE_OPCODE_DO_REBASE_ULEB_TIMES => {
                let count = read_uleb128(stream, &mut pos);
                for _ in 0..count {
                    entries.push(RebaseEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        rebase_type,
                    });
                    seg_offset = seg_offset.wrapping_add(pointer_size);
                }
            }
            REBASE_OPCODE_DO_REBASE_ADD_ADDR_ULEB => {
                entries.push(RebaseEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    rebase_type,
                });
                let add = read_uleb128(stream, &mut pos);
                seg_offset = seg_offset.wrapping_add(add + pointer_size);
            }
            REBASE_OPCODE_DO_REBASE_ULEB_TIMES_SKIPPING_ULEB => {
                let count = read_uleb128(stream, &mut pos);
                let skip = read_uleb128(stream, &mut pos);
                for _ in 0..count {
                    entries.push(RebaseEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        rebase_type,
                    });
                    seg_offset = seg_offset.wrapping_add(skip + pointer_size);
                }
            }
            other => {
                log::debug!("unknown rebase opcode {:#x} at pos {}", other >> 4, pos);
            }
        }
    }

    entries
}

// ── Classic bind opcode decoder ────────────────────────────────────

/// Parse a bind opcode stream (regular or lazy).
pub fn parse_binds(data: &[u8], bind_off: u32, bind_size: u32, is_lazy: bool) -> Vec<BindEntry> {
    if bind_size == 0 {
        return Vec::new();
    }
    let start = bind_off as usize;
    let end = start + bind_size as usize;
    if end > data.len() {
        return Vec::new();
    }

    let stream = &data[start..end];
    let mut pos = 0usize;
    let mut entries = Vec::new();
    let mut seg_index: usize = 0;
    let mut seg_offset: u64 = 0;
    let mut bind_type: u8 = BIND_TYPE_POINTER;
    let mut dylib_ordinal: i64 = 0;
    let mut symbol_name = String::new();
    let mut addend: i64 = 0;
    let mut is_weak = false;
    let pointer_size: u64 = 8;

    while pos < stream.len() {
        let byte = stream[pos];
        pos += 1;
        let opcode = byte & BIND_OPCODE_MASK;
        let immediate = byte & BIND_IMMEDIATE_MASK;

        match opcode {
            BIND_OPCODE_DONE => {
                if !is_lazy {
                    break;
                }
            }
            BIND_OPCODE_SET_DYLIB_ORDINAL_IMM => {
                dylib_ordinal = i64::from(immediate);
            }
            BIND_OPCODE_SET_DYLIB_ORDINAL_ULEB => {
                dylib_ordinal = read_uleb128(stream, &mut pos).cast_signed();
            }
            BIND_OPCODE_SET_DYLIB_SPECIAL_IMM => {
                if immediate == 0 {
                    dylib_ordinal = 0;
                } else {
                    dylib_ordinal = i64::from((0xF0 | immediate).cast_signed());
                }
            }
            BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM => {
                is_weak = (immediate & 0x01) != 0;
                symbol_name = read_cstring(stream, &mut pos);
            }
            BIND_OPCODE_SET_TYPE_IMM => {
                bind_type = immediate;
            }
            BIND_OPCODE_SET_ADDEND_SLEB => {
                addend = read_sleb128(stream, &mut pos);
            }
            BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB => {
                seg_index = immediate as usize;
                seg_offset = read_uleb128(stream, &mut pos);
            }
            BIND_OPCODE_ADD_ADDR_ULEB => {
                seg_offset = seg_offset.wrapping_add(read_uleb128(stream, &mut pos));
            }
            BIND_OPCODE_DO_BIND => {
                entries.push(BindEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    bind_type,
                    dylib_ordinal,
                    symbol_name: symbol_name.clone(),
                    addend,
                    is_weak,
                    is_lazy,
                });
                seg_offset = seg_offset.wrapping_add(pointer_size);
            }
            BIND_OPCODE_DO_BIND_ADD_ADDR_ULEB => {
                entries.push(BindEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    bind_type,
                    dylib_ordinal,
                    symbol_name: symbol_name.clone(),
                    addend,
                    is_weak,
                    is_lazy,
                });
                let add = read_uleb128(stream, &mut pos);
                seg_offset = seg_offset.wrapping_add(add + pointer_size);
            }
            BIND_OPCODE_DO_BIND_ADD_ADDR_IMM_SCALED => {
                entries.push(BindEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    bind_type,
                    dylib_ordinal,
                    symbol_name: symbol_name.clone(),
                    addend,
                    is_weak,
                    is_lazy,
                });
                seg_offset = seg_offset.wrapping_add((u64::from(immediate) + 1) * pointer_size);
            }
            BIND_OPCODE_DO_BIND_ULEB_TIMES_SKIPPING_ULEB => {
                let count = read_uleb128(stream, &mut pos);
                let skip = read_uleb128(stream, &mut pos);
                for _ in 0..count {
                    entries.push(BindEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        bind_type,
                        dylib_ordinal,
                        symbol_name: symbol_name.clone(),
                        addend,
                        is_weak,
                        is_lazy,
                    });
                    seg_offset = seg_offset.wrapping_add(skip + pointer_size);
                }
            }
            other => {
                log::debug!("unknown bind opcode {:#x} at pos {}", other >> 4, pos);
            }
        }
    }

    entries
}
