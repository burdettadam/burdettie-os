//! Exercise the raw pointer boundary with real allocations under Miri.
use super::*;
use core::mem::MaybeUninit;

#[test]
fn candidate_table_uses_exactly_the_admitted_rows() {
    for count in [0, LIMIT, LIMIT + 1] {
        let mut input = vec![0]; // unaligned FAT32 prefix
        input.extend(0xcafebabeu32.to_le_bytes());
        input.extend((count as u32).to_le_bytes());
        for i in 0..count as u32 {
            input.extend(
                [7, 3, 2048 + i, 1, 0]
                    .into_iter()
                    .flat_map(u32::to_le_bytes),
            );
        }
        let bytes = &input[1..];
        let mut table = MaybeUninit::<Table>::uninit();
        // SAFETY: each input slice is live and the output has space for one full Table.
        let result = unsafe {
            assert_eq!(bm_is_fat_v1(bytes.as_ptr()), 1);
            bm_candidates_v1(
                bytes.as_ptr(),
                bytes.len(),
                4096,
                table.as_mut_ptr(),
                size_of::<Table>(),
            )
        };
        if count > LIMIT {
            assert_eq!(result, INVALID);
        } else {
            assert_eq!(result, OK);
            // SAFETY: success initializes count and exactly that many rows.
            // Never create a reference to the partially initialized table.
            unsafe {
                assert_eq!((*table.as_ptr()).count as usize, count);
                for i in 0..count {
                    assert_eq!((*table.as_ptr()).rows[i].offset, 2048 + i as u64);
                }
            }
        }
    }
}

#[test]
fn inspect_publishes_only_after_the_last_command() {
    let bytes: Vec<_> = [
        0xfeedfacf, 0x01000007, 3, 2, 2, 16, 0, 0, 0x70000000, 8, 0x70000001, 8,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let mut info = MaybeUninit::<Info>::uninit();
    for n in 0..=bytes.len() {
        let mut offsets = [u32::MAX; 3];
        // SAFETY: n never exceeds the readable prefix, and the output buffers
        // are separate live allocations with room for one record and two offsets.
        let status = unsafe {
            bm_inspect_v1(
                bytes.as_ptr(),
                n,
                4096,
                4096,
                offsets.as_mut_ptr(),
                2,
                info.as_mut_ptr(),
                size_of::<Info>(),
            )
        };
        if n < bytes.len() {
            assert_eq!(status, INVALID);
            assert_eq!(offsets, [u32::MAX; 3]);
        } else {
            assert_eq!(status, OK);
            assert_eq!(offsets, [0, 8, u32::MAX]);
            // SAFETY: a successful inspection wrote the entire record.
            assert_eq!(unsafe { info.assume_init_ref() }.width, 64);
        }
    }
}

#[test]
fn layout_and_protection_outputs_are_bounded() {
    let request = Request {
        address: 0x1000,
        size: 16384,
        offset: 0,
        file_size: 2,
        slice_size: 2,
        slice_offset: 0,
        host_page: 16384,
        tail_alignment: 1,
    };
    let mut layout = MaybeUninit::<Layout>::uninit();
    // SAFETY: both pointers cover one disjoint, correctly aligned record.
    let layout = unsafe {
        assert_eq!(
            bm_layout_v1(
                &request,
                size_of::<Request>(),
                layout.as_mut_ptr(),
                size_of::<Layout>()
            ),
            OK
        );
        layout.assume_init()
    };
    assert_eq!(
        (layout.page_start, layout.page_end, layout.copy),
        (0, 32768, 1)
    );
    let mut ranges = [Interval {
        start: 0,
        end: 0,
        bits: 1,
        reserved: 0,
    }; LIMIT];
    for (i, r) in ranges.iter_mut().enumerate() {
        r.start = 2 * i as u64;
        r.end = r.start + 3;
        r.bits = 1 << (i % 2);
    }
    let mut out = [MaybeUninit::<Interval>::uninit(); 2 * LIMIT];
    let mut written = 0;
    // SAFETY: array lengths match the arguments and the count is separate.
    unsafe {
        assert_eq!(
            bm_protections_v1(
                ranges.as_ptr(),
                LIMIT,
                out.as_mut_ptr().cast(),
                out.len(),
                &mut written
            ),
            OK
        );
        assert_eq!(written, 2 * LIMIT - 1);
        for (i, item) in out[..written].iter().enumerate() {
            assert_eq!(item.assume_init_ref().bits, [1, 3, 2, 3][i % 4]);
        }
    }
}
