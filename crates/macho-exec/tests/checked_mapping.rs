//! No SDK, compiled Mach-O binaries or guest execution required.
mod common;

use common::{default_mapper, default_unwind};
use macho_exec::{ExecError, MappedImage};
use macho_map::{MapRegion, MappingPlan};
use macho_types::segment::VmProt;

fn synthetic_region(name: &str, vmaddr: u64, vmsize: u64, filesize: u64) -> MapRegion {
    MapRegion {
        segment_name: name.into(),
        vmaddr,
        vmsize,
        fileoff: 0,
        filesize,
        protection: VmProt::READ,
        max_protection: VmProt::READ,
        zerofill_size: vmsize.saturating_sub(filesize),
    }
}

#[test]
fn invalid_source_and_destination_ranges_are_rejected() {
    let mut bad_file = synthetic_region("file", 0, 4096, 1);
    bad_file.fileoff = u64::MAX;
    for region in [
        bad_file,
        synthetic_region("wrap", u64::MAX, 2, 1),
        synthetic_region("copy", 0, 1, 2),
        synthetic_region("eof", 0, 4096, 3),
    ] {
        let plan = MappingPlan {
            regions: vec![region],
        };
        assert!(matches!(
            MappedImage::map(&plan, &[1, 2], default_mapper(), default_unwind()),
            Err(ExecError::SegmentOutOfBounds { .. })
        ));
    }
}

#[test]
fn out_of_order_segments_share_a_page_without_extending_beyond_it() -> Result<(), ExecError> {
    let mapper = default_mapper();
    let page = mapper.page_size();
    let mut text = synthetic_region("text", 8192 + 7, 8, 1);
    text.protection |= VmProt::EXECUTE;
    text.max_protection = text.protection;
    let plan = MappingPlan {
        regions: vec![text, synthetic_region("first", 8192, 7, 1)],
    };
    let image = MappedImage::map(&plan, &[42], mapper, default_unwind())?;
    assert_eq!(image.total_mapped_size(), page);
    assert_eq!(image.segment("text").map(|s| s.size), Some(page - 7));
    assert!(image.segment_ptr_mut("text", (page - 7) as u64).is_none());
    image.protect_executable()?;
    image.protect()
}

/// Observe kernel permissions independently of the planner and MemoryMapper.
#[cfg(target_os = "linux")]
#[test]
fn linux_mapping_copies_zero_fills_and_seals_only_the_declared_pages(
) -> Result<(), Box<dyn std::error::Error>> {
    let mapper = default_mapper();
    let host_page = mapper.page_size();
    let page = host_page as u64;
    let base = 0x1_0000_0000;
    let mut text = synthetic_region("__TEXT", base, page, 3);
    text.protection |= VmProt::EXECUTE;
    text.max_protection = text.protection;
    let mut data = synthetic_region("__DATA", base + page * 2 + 7, page - 7, 2);
    data.protection |= VmProt::WRITE;
    data.max_protection = data.protection;
    data.fileoff = 3;
    let plan = MappingPlan {
        regions: vec![
            synthetic_region("__PAGEZERO", 0, base, 0),
            synthetic_region("__DATA_CONST", base + page * 3, page + 1, 0),
            data,
            text,
            synthetic_region("shared", base + page * 2, 7, 1),
        ],
    };
    let input = [1, 2, 3, 4, 5, 6];
    let image = MappedImage::map(&plan, &input, mapper, default_unwind())?;
    let text = image.text_base()?;
    let start = text as usize;
    assert_eq!(start as u64 % page, 0);
    assert_eq!(image.total_mapped_size() as u64, 5 * page);
    assert_eq!(image.preferred_base(), base);
    assert!(image.segment("__PAGEZERO").is_none());
    let permissions = || -> std::io::Result<Vec<String>> {
        let maps = std::fs::read_to_string("/proc/self/maps")?;
        (0..5)
            .map(|i| {
                let addr = start + i * host_page;
                maps.lines()
                    .find_map(|line| {
                        let mut words = line.split_whitespace();
                        let (lo, hi) = words.next()?.split_once('-')?;
                        let span = usize::from_str_radix(lo, 16).ok()?
                            ..usize::from_str_radix(hi, 16).ok()?;
                        let rights = words.next()?.get(..3)?;
                        span.contains(&addr).then(|| rights.to_owned())
                    })
                    .ok_or_else(|| std::io::Error::other("reserved page missing"))
            })
            .collect()
    };
    assert_eq!(permissions()?, ["rw-"; 5]);
    // SAFETY: the image owns five contiguous readable pages. No pointers
    // escape this check and no memory is modified while the slice is live.
    let copied = unsafe { std::slice::from_raw_parts(text, image.total_mapped_size()) };
    let mut expected = vec![0; copied.len()];
    expected[..3].copy_from_slice(&input[..3]);
    let shared = host_page * 2;
    expected[shared] = 1;
    expected[shared + 7..shared + 9].copy_from_slice(&input[3..5]);
    assert!(copied == expected, "unexpected file data or zero fill");
    image.protect_executable()?;
    assert_eq!(permissions()?, ["r-x", "rw-", "rw-", "rw-", "rw-"]);
    image.protect()?;
    assert_eq!(permissions()?, ["r-x", "---", "rw-", "r--", "r--"]);
    Ok(())
}
