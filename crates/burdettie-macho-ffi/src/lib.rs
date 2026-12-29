//! Private ABI. C owns every buffer. Panics never unwind across the ABI.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

use burdettie_macho_core::{
    is_fat,
    mapping::{protection_runs, Extent, Run, Span},
    Error, Image, Universal,
};
use core::mem::size_of;

// object links alloc for other readers. This static archive is loaded
// before guest setup completes and must never call the host allocator.
#[cfg(not(test))]
mod runtime {
    use core::alloc::{GlobalAlloc, Layout};

    #[global_allocator]
    static NO_HEAP: NoHeap = NoHeap;
    struct NoHeap;

    // SAFETY: every allocation is rejected. No valid pointer can ever
    // require deallocation. The v1 calls use stack and caller storage only.
    unsafe impl GlobalAlloc for NoHeap {
        unsafe fn alloc(&self, _: Layout) -> *mut u8 {
            core::ptr::null_mut()
        }
        unsafe fn dealloc(&self, _: *mut u8, _: Layout) {}
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
        extern "C" {
            fn abort() -> !;
        }
        // SAFETY: the host C runtime's abort takes no arguments and
        // terminates this process. No unwind may cross a C frame.
        unsafe { abort() }
    }
}

const OK: i32 = 0;
const NOT_FAT: i32 = 1;
const INVALID: i32 = 2;
const CAPACITY: i32 = 3;
const MALFORMED: i32 = 4;
const SHORT: i32 = 5;
const BAD_PATH: i32 = 6;
const ADDRESS_32: i32 = 7;
const FILE_RANGE: i32 = 8;
const SHORT_THREAD: i32 = 9;
const BAD_THREAD: i32 = 10;
const LIMIT: usize = 64;

#[repr(C)]
pub struct Arch {
    offset: u64,
    size: u64,
    cpu: u32,
    subtype: u32,
    index: u32,
    align: u32,
}

#[repr(C)]
pub struct Table {
    rows: [Arch; LIMIT],
    count: u32,
    reserved: u32,
}

#[repr(C)]
pub struct Info {
    base: u64,
    span: u64,
    cpu: u32,
    subtype: u32,
    width: u32,
    big_endian: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Request {
    address: u64,
    size: u64,
    offset: u64,
    file_size: u64,
    slice_size: u64,
    slice_offset: u64,
    host_page: u64,
    tail_alignment: u64,
}

#[repr(C)]
pub struct Layout {
    end: u64,
    page_start: u64,
    page_end: u64,
    file_offset: u64,
    zero_start: u64,
    zero_end: u64,
    anonymous_start: u64,
    copy: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Interval {
    start: u64,
    end: u64,
    bits: u32,
    reserved: u32,
}

const _: () = {
    assert!(size_of::<Arch>() == 32 && size_of::<Table>() == 2056);
    assert!(size_of::<Info>() == 32 && size_of::<Request>() == 64);
    assert!(size_of::<Layout>() == 64 && size_of::<Interval>() == 24);
};

fn valid<T>(ptr: *const T, n: usize) -> bool {
    !ptr.is_null() && ptr.is_aligned() && n <= isize::MAX as usize / size_of::<T>()
}

/// # Safety
/// A non-null pointer must identify four readable bytes.
#[no_mangle]
pub unsafe extern "C" fn bm_is_fat_v1(p: *const u8) -> i32 {
    if p.is_null() {
        return 0;
    }
    // SAFETY: caller provides the four-byte magic.
    i32::from(is_fat(unsafe { core::slice::from_raw_parts(p, 4) }))
}

/// # Safety
/// Caller supplies a stable readable prefix and disjoint writable table.
#[no_mangle]
pub unsafe extern "C" fn bm_candidates_v1(
    p: *const u8,
    n: usize,
    file_size: u64,
    out: *mut Table,
    out_size: usize,
) -> i32 {
    if !valid(p, n) || !valid(out, 1) || out_size != size_of::<Table>() {
        return INVALID;
    }
    // SAFETY: the caller owns this prefix for the duration of the call.
    let bytes = unsafe { core::slice::from_raw_parts(p, n) };
    if !is_fat(bytes) {
        return NOT_FAT;
    }
    let Ok(table) = Universal::parse(bytes, file_size, LIMIT) else {
        return INVALID;
    };
    // A typical table has one or two rows. Initialize only the candidates
    // returned to the caller instead of clearing and copying 64 entries.
    let mut count = 0;
    for row in table.candidates().flatten() {
        let arch = Arch {
            offset: row.offset,
            size: row.size,
            cpu: row.cpu,
            subtype: row.subtype,
            index: row.index as u32,
            align: row.align,
        };
        // SAFETY: rows is the first field of repr(C) Table. The table parser
        // bounded the total number of rows by LIMIT before iteration.
        unsafe { out.cast::<Arch>().add(count).write(arch) }
        count += 1;
    }
    // SAFETY: caller provided a full, aligned Table. C reads only rows
    // below count, all of which were initialized above.
    unsafe {
        (*out).reserved = 0;
        (*out).count = count as u32;
    }
    OK
}

/// # Safety
/// Metadata must be immutable and readable for n bytes. The output record
/// and capacity u32 offsets are writable and disjoint from all other buffers.
#[no_mangle]
pub unsafe extern "C" fn bm_inspect_v1(
    p: *const u8,
    n: usize,
    slice_size: u64,
    alignment: u64,
    offsets: *mut u32,
    capacity: usize,
    out: *mut Info,
    out_size: usize,
) -> i32 {
    if !valid(p, n)
        || !valid(out, 1)
        || out_size != size_of::<Info>()
        || n as u64 > slice_size
        || !alignment.is_power_of_two()
    {
        return INVALID;
    }
    // SAFETY: metadata is a private, stable copy supplied by the caller.
    let bytes = unsafe { core::slice::from_raw_parts(p, n) };
    let Ok(image) = Image::parse(bytes) else {
        return INVALID;
    };
    let h = image.header();
    let wide = h.reserved.is_some();
    let header_len = if wide { 32 } else { 28 };
    if n - header_len != h.command_bytes as usize {
        return INVALID;
    }
    if capacity < h.count as usize {
        return CAPACITY;
    }
    if h.count != 0 && !valid(offsets, capacity) {
        return INVALID;
    }
    let mut span = Span::default();
    let mut count = 0;
    for cmd in image.commands() {
        let cmd = match cmd {
            Ok(cmd) => cmd,
            Err(Error::TruncatedThread) => return SHORT_THREAD,
            Err(_) => return MALFORMED,
        };
        let segment = match cmd.check_loader_record() {
            Ok(segment) => segment,
            Err(Error::InvalidPath) => return BAD_PATH,
            Err(Error::TruncatedThread) => return SHORT_THREAD,
            Err(Error::InvalidThread) => return BAD_THREAD,
            Err(Error::TruncatedCommand | Error::InvalidSegment) => return SHORT,
            Err(_) => return MALFORMED,
        };
        if let Some(s) = segment {
            if s.fileoff
                .checked_add(s.filesize)
                .is_none_or(|end| end > slice_size)
            {
                return FILE_RANGE;
            }
            if !wide && s.vmaddr + s.vmsize > 1u64 << 32 {
                return ADDRESS_32;
            }
            // Debug-only segments may have file bytes but no VM coverage.
            if s.vmsize == 0 || s.name == b"__PAGEZERO" {
                continue;
            }
            let ex = Extent {
                address: s.vmaddr,
                size: s.vmsize,
                offset: s.fileoff,
                file_size: s.filesize,
            };
            if span.include(ex, slice_size).is_err() {
                return INVALID;
            }
            count += 1;
            if count > LIMIT {
                return CAPACITY;
            }
        }
    }
    let (base, span) = if count == 0 {
        (0, 0)
    } else {
        let Ok(range) = span.reservation(alignment) else {
            return INVALID;
        };
        (range.start, range.end - range.start)
    };
    // Publish only after validating the entire immutable command area.
    for (i, cmd) in image.commands().enumerate() {
        let Ok(cmd) = cmd else { return INVALID };
        // SAFETY: i < header.count <= capacity. Offsets fit sizeofcmds (u32).
        unsafe {
            offsets
                .add(i)
                .write((cmd.offset() - header_len as u64) as u32)
        }
    }
    // SAFETY: out points to one checked, exclusive record.
    unsafe {
        out.write(Info {
            base,
            span,
            cpu: h.cpu,
            subtype: h.subtype,
            width: if wide { 64 } else { 32 },
            big_endian: u32::from(h.big_endian),
        })
    }
    OK
}

/// # Safety
/// Input and output each cover one complete, non-overlapping record.
#[no_mangle]
pub unsafe extern "C" fn bm_layout_v1(
    input: *const Request,
    input_size: usize,
    out: *mut Layout,
    out_size: usize,
) -> i32 {
    if !valid(input, 1)
        || !valid(out, 1)
        || input_size != size_of::<Request>()
        || out_size != size_of::<Layout>()
    {
        return INVALID;
    }
    // SAFETY: checked layout, caller guarantees initialized storage.
    let r = unsafe { input.read() };
    let ex = Extent {
        address: r.address,
        size: r.size,
        offset: r.offset,
        file_size: r.file_size,
    };
    let Ok(l) = ex.layout(r.slice_size, r.slice_offset, r.host_page, r.tail_alignment) else {
        return INVALID;
    };
    // SAFETY: out is disjoint writable storage for a Layout.
    unsafe {
        out.write(Layout {
            end: l.end,
            page_start: l.pages.start,
            page_end: l.pages.end,
            file_offset: l.file_offset,
            zero_start: l.zero.start,
            zero_end: l.zero.end,
            anonymous_start: l.anonymous.start,
            copy: u32::from(l.copy),
            reserved: 0,
        })
    }
    OK
}

/// # Safety
/// Caller provides count initialized input intervals, capacity writable
/// output intervals, and a writable count. All three regions are disjoint.
#[no_mangle]
pub unsafe extern "C" fn bm_protections_v1(
    input: *const Interval,
    count: usize,
    out: *mut Interval,
    capacity: usize,
    written: *mut usize,
) -> i32 {
    if count > LIMIT || capacity < count * 2 {
        return CAPACITY;
    }
    if !valid(input, count) || !valid(out, capacity) || !valid(written, 1) {
        return INVALID;
    }
    // SAFETY: caller supplies a stable array of count initialized intervals.
    let input = unsafe { core::slice::from_raw_parts(input, count) };
    let mut ranges = [Run {
        start: 0,
        end: 0,
        bits: 0,
    }; LIMIT];
    for (r, item) in ranges.iter_mut().zip(input) {
        if item.start >= item.end || item.reserved != 0 {
            return INVALID;
        }
        *r = Run {
            start: item.start,
            end: item.end,
            bits: item.bits,
        };
    }
    let mut used = 0;
    for r in protection_runs(&ranges[..count]) {
        if used >= capacity {
            return CAPACITY;
        }
        // SAFETY: used is in the writable interval array.
        unsafe {
            out.add(used).write(Interval {
                start: r.start,
                end: r.end,
                bits: r.bits,
                reserved: 0,
            })
        }
        used += 1;
    }
    // SAFETY: checked non-null, aligned, disjoint output counter.
    unsafe { written.write(used) }
    OK
}
