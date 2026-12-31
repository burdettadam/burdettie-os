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

#[test]
fn writable_data_starts_on_an_independent_page_before_constructors() -> Result<(), ExecError> {
    let mapper = default_mapper();
    let page = mapper.page_size();
    let mut text = synthetic_region("__TEXT", 0, 4096, 1);
    text.protection |= VmProt::EXECUTE;
    text.max_protection = text.protection;
    let mut data = synthetic_region("__DATA", 4096, 4096, 1);
    data.protection |= VmProt::WRITE;
    data.max_protection = data.protection;
    let plan = MappingPlan {
        regions: vec![data, text],
    };
    let image = MappedImage::map(&plan, &[42], mapper, default_unwind())?;
    let text = image.text_base()?;
    let data = image.segment_ptr_mut("__DATA", 0).unwrap();
    assert_eq!(data.addr() - text.addr(), 4096);
    assert_eq!(data.addr() % page, 0);
    assert_eq!(text.addr() % 4096, 0);
    assert_eq!(0_u64.wrapping_add_signed(image.slide), text as u64);
    image.protect_executable()?;
    // SAFETY: both mapped segments contain the copied byte. Only the
    // independently writable data page is modified, as by a constructor.
    unsafe {
        assert_eq!(*text, 42);
        assert_eq!(*data, 42);
        *data = 7;
    }
    image.protect()?;
    // SAFETY: __DATA remains readable through finalization.
    assert_eq!(unsafe { *data }, 7);
    Ok(())
}

#[test]
fn inseparable_code_and_data_fail_before_guest_execution() -> Result<(), ExecError> {
    let mut text = synthetic_region("__TEXT", 0, 8, 1);
    text.protection |= VmProt::EXECUTE;
    text.max_protection = text.protection;
    let mut data = synthetic_region("__DATA", 8, 8, 1);
    data.protection |= VmProt::WRITE;
    data.max_protection = data.protection;
    let plan = MappingPlan {
        regions: vec![text, data],
    };
    let image = MappedImage::map(&plan, &[1], default_mapper(), default_unwind())?;
    for result in [image.protect_executable(), image.protect()] {
        assert!(matches!(
            result,
            Err(ExecError::MprotectFailed { source, .. })
                if source.kind() == std::io::ErrorKind::Unsupported
        ));
    }
    Ok(())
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

mod chained {
    use super::*;
    use macho_exec::{apply_chained_fixups, SymbolResolver};
    use macho_fixtures::chained::{image, BASE, CHAINS, SLOTS};
    use macho_parse::{parse, ParsedMachO};
    use std::cell::Cell;

    #[derive(Default)]
    struct Resolver(Cell<usize>);

    impl SymbolResolver for Resolver {
        fn resolve(&self, name: &str) -> Option<u64> {
            self.0.set(self.0.get() + 1);
            (name == "_foo").then_some(0x2000)
        }
    }

    fn map(bytes: &[u8]) -> (ParsedMachO, MappedImage) {
        let parsed = parse(bytes).unwrap();
        let plan = MappingPlan::from_parsed(&parsed);
        let mapped = MappedImage::map(&plan, bytes, default_mapper(), default_unwind()).unwrap();
        (parsed, mapped)
    }

    fn slots(mapped: &MappedImage) -> [u64; 3] {
        let data = mapped.segment("__DATA").unwrap();
        assert!(data.size >= 24);
        // SAFETY: the synthetic segment holds three initialized words and is
        // still readable in this test. No fixture is ever executed.
        unsafe { data.base.cast::<[u64; 3]>().read_unaligned() }
    }

    #[test]
    fn applies_all_chains_from_immutable_file_bytes() {
        let bytes = image();
        let (parsed, mapped) = map(&bytes);
        let resolver = Resolver::default();
        let base = BASE.wrapping_add_signed(mapped.slide);
        // Reapplying the same plan must never decode the already patched words.
        for _ in 0..2 {
            assert_eq!(
                apply_chained_fixups(&mapped, &parsed, &bytes, &resolver).unwrap(),
                (2, 1)
            );
            assert_eq!(slots(&mapped), [base + 0x1234, 0x1ffc, base + 0x1020]);
        }
        assert_eq!(resolver.0.get(), 2);
    }

    #[test]
    fn reused_sites_follow_the_current_mapping_and_resolver_only() {
        use macho_exec::{ChainedFixupCache, ImageRegistry};
        use std::sync::Arc;

        struct Address(u64);
        impl SymbolResolver for Address {
            fn resolve(&self, name: &str) -> Option<u64> {
                (name == "_foo").then_some(self.0)
            }
        }

        let bytes: Arc<[u8]> = image().into();
        let parsed = Arc::new(parse(&bytes).unwrap());
        let cache = ChainedFixupCache::new(&parsed, &bytes);
        let mut live = Vec::new();
        // Cold, recording and replay use three simultaneously live mappings.
        for address in [0x2000, 0x3000, 0x4000] {
            let mut registry = ImageRegistry::new(default_mapper(), default_unwind());
            registry
                .load_preparsed("app", parsed.clone(), bytes.clone())
                .unwrap();
            registry
                .apply_all_fixups_with_cache(&Address(address), Some(&cache))
                .unwrap();
            let mapped = &registry.get("app").unwrap().image;
            let base = BASE.wrapping_add_signed(mapped.slide);
            assert_eq!(slots(mapped), [base + 0x1234, address - 4, base + 0x1020]);
            live.push(registry);
        }

        // A different byte allocation with identical header and size cannot
        // reuse the cached plan, even when given the original parse.
        let mut other = image();
        other[SLOTS + 16..CHAINS].copy_from_slice(&((1_u64 << 63) | 1).to_le_bytes());
        let mut registry = ImageRegistry::new(default_mapper(), default_unwind());
        registry
            .load_preparsed("app", parsed, other.into())
            .unwrap();
        let before = slots(&registry.get("app").unwrap().image);
        let resolver = Resolver::default();
        assert!(matches!(
            registry.apply_all_fixups_with_cache(&resolver, Some(&cache)),
            Err(ExecError::InvalidChainedFixups(_))
        ));
        assert_eq!(resolver.0.get(), 0);
        assert_eq!(slots(&registry.get("app").unwrap().image), before);

        // Conversely the same bytes with different segment metadata must
        // be preflighted again before any bind is resolved.
        let mut altered = parse(&bytes).unwrap();
        altered.segments[1].filesize = 16;
        let mut registry = ImageRegistry::new(default_mapper(), default_unwind());
        registry
            .load_preparsed("app", Arc::new(altered), bytes)
            .unwrap();
        assert!(matches!(
            registry.apply_all_fixups_with_cache(&resolver, Some(&cache)),
            Err(ExecError::InvalidChainedFixups(_))
        ));
        assert_eq!(resolver.0.get(), 0);
    }

    #[test]
    fn missing_weak_import_stays_null_even_with_a_nonzero_addend() {
        for weak in [true, false] {
            let mut bytes = image();
            bytes[CHAINS + 74] = u8::from(weak);
            bytes[CHAINS + 88..CHAINS + 92].copy_from_slice(b"_bar");
            let (parsed, mapped) = map(&bytes);
            let before = slots(&mapped);
            let resolver = Resolver::default();
            apply_chained_fixups(&mapped, &parsed, &bytes, &resolver).unwrap();
            let value = slots(&mapped)[1];
            assert_ne!(value, before[1]);
            assert_eq!(value == 0, weak);
            assert_eq!(resolver.0.get(), 1);
        }
    }

    #[test]
    fn invalid_last_ordinal_leaves_earlier_slots_and_resolver_untouched() {
        let mut bytes = image();
        bytes[SLOTS + 16..CHAINS].copy_from_slice(&((1_u64 << 63) | 1).to_le_bytes());
        let (parsed, mapped) = map(&bytes);
        let before = slots(&mapped);
        let resolver = Resolver::default();
        assert!(matches!(
            apply_chained_fixups(&mapped, &parsed, &bytes, &resolver),
            Err(ExecError::InvalidChainedFixups(_))
        ));
        assert_eq!(resolver.0.get(), 0);
        assert_eq!(slots(&mapped), before);
    }

    #[test]
    fn destination_must_match_the_source_file_range_even_with_spare_host_page_space() {
        let bytes = image();
        let (parsed, mut mapped) = map(&bytes);
        let before = slots(&mapped);
        mapped
            .segments
            .iter_mut()
            .find(|s| s.name == "__DATA")
            .unwrap()
            .filesize = 16;
        let resolver = Resolver::default();
        assert!(matches!(
            apply_chained_fixups(&mapped, &parsed, &bytes, &resolver),
            Err(ExecError::FixupSegmentOutOfRange { .. })
        ));
        assert_eq!(resolver.0.get(), 0);
        assert_eq!(slots(&mapped), before);
    }
}
