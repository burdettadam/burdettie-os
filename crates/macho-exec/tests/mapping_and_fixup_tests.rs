//! Tests for segment mapping, chained fixup application, memory protection,
//! stub resolution, entry-point computation, drop safety, and multi-fixture mapping.

mod common;

use macho_exec::{apply_binds, apply_chained_fixups, ExecError, MappedImage};
use macho_map::MappingPlan;
use macho_parse::{parse, BindEntry, FixupModel, Fixups};
use macho_resolve::BindingReport;

use common::{default_mapper, default_stub_resolver, default_unwind, read_fixture};

// ── Mapping tests ──────────────────────────────────────────────────

#[test]
fn map_simple_cli_segments() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    // Should have segments (excluding __PAGEZERO)
    assert!(
        !image.segments.is_empty(),
        "should map at least one segment"
    );

    // Should NOT include __PAGEZERO
    assert!(
        image.segment("__PAGEZERO").is_none(),
        "should skip __PAGEZERO"
    );

    // Should have __TEXT and __DATA_CONST
    assert!(image.segment("__TEXT").is_some(), "should have __TEXT");
    assert!(
        image.segment("__DATA_CONST").is_some(),
        "should have __DATA_CONST"
    );
}

#[test]
fn mapped_text_contains_code() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    let text = image.segment("__TEXT").unwrap();
    assert!(text.size > 0, "__TEXT should have non-zero size");

    // The mapped data should contain the Mach-O header (magic at offset 0)
    let magic = unsafe {
        let ptr = text.base as *const u32;
        ptr.read_unaligned()
    };
    assert_eq!(
        magic, 0xFEEDFACF,
        "mapped __TEXT should start with MH_MAGIC_64"
    );
}

#[test]
fn mapped_total_size_reasonable() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    let total = image.total_mapped_size();
    // simple_cli is small — total mapped should be reasonable (< 1MB)
    assert!(total > 0, "should have non-zero total mapped size");
    assert!(
        total < 1024 * 1024,
        "total mapped size should be < 1MB for simple_cli"
    );
}

#[test]
fn mapped_segments_have_valid_bases() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    for seg in &image.segments {
        assert!(
            !seg.base.is_null(),
            "segment {} should have non-null base",
            seg.name
        );
        assert!(
            seg.size > 0,
            "segment {} should have non-zero size",
            seg.name
        );
    }
}

#[test]
fn map_dylib_chain_app() {
    let Some(data) = read_fixture("dylib_chain/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();
    assert!(image.segment("__TEXT").is_some());
}

#[test]
fn apply_binds_skips_out_of_bounds_lazy_binds() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);
    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    let fixups = Fixups {
        model: FixupModel::Classic,
        rebases: Vec::new(),
        binds: Vec::new(),
        weak_binds: Vec::new(),
        lazy_binds: vec![BindEntry {
            segment_index: 0,
            segment_offset: image.segments[0].size as u64 + 8,
            bind_type: 1,
            dylib_ordinal: 1,
            symbol_name: "_missing_lazy".to_string(),
            addend: 0,
            is_weak: false,
            is_lazy: true,
        }],
        chained: Vec::new(),
    };
    let bindings = BindingReport {
        bindings: Vec::new(),
        failed: Vec::new(),
        bound_count: 0,
        weak_unbound_count: 0,
    };

    let applied = apply_binds(&image, &fixups, &bindings).unwrap();
    assert_eq!(applied, 0, "malformed lazy binds should be skipped");
}

#[test]
fn apply_binds_keeps_regular_bind_bounds_strict() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);
    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    let fixups = Fixups {
        model: FixupModel::Classic,
        rebases: Vec::new(),
        binds: vec![BindEntry {
            segment_index: 0,
            segment_offset: image.segments[0].size as u64 + 8,
            bind_type: 1,
            dylib_ordinal: 1,
            symbol_name: "_regular".to_string(),
            addend: 0,
            is_weak: false,
            is_lazy: false,
        }],
        weak_binds: Vec::new(),
        lazy_binds: Vec::new(),
        chained: Vec::new(),
    };
    let bindings = BindingReport {
        bindings: Vec::new(),
        failed: Vec::new(),
        bound_count: 0,
        weak_unbound_count: 0,
    };

    let err = apply_binds(&image, &fixups, &bindings).unwrap_err();
    assert!(matches!(err, ExecError::FixupOffsetOutOfBounds { .. }));
}

#[test]
fn map_framework_app() {
    let Some(data) = read_fixture("framework_style/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();
    assert!(image.segment("__TEXT").is_some());
    assert!(image.segment("__DATA_CONST").is_some());
}

// ── Fixup application tests ────────────────────────────────────────

#[test]
fn apply_chained_fixups_simple_cli() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();
    let resolver = default_stub_resolver();

    let result = apply_chained_fixups(&image, &parsed, &data, &resolver);
    assert!(result.is_ok(), "chained fixup application should succeed");

    let (rebases, binds) = result.unwrap();
    // simple_cli has at least 1 bind (printf)
    assert!(
        binds > 0,
        "should bind at least one symbol (printf): got {binds}"
    );
    let _ = rebases; // may be 0 with slide=0
}

#[test]
fn got_patched_after_chained_fixups() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();
    let resolver = default_stub_resolver();

    // Read GOT before fixups
    let got_before = if let Some(data_const) = image.segment("__DATA_CONST") {
        unsafe {
            let ptr = data_const.base as *const u64;
            ptr.read_unaligned()
        }
    } else {
        return;
    };

    apply_chained_fixups(&image, &parsed, &data, &resolver).unwrap();

    // Read GOT after fixups
    let got_after = {
        let data_const = image.segment("__DATA_CONST").unwrap();
        unsafe {
            let ptr = data_const.base as *const u64;
            ptr.read_unaligned()
        }
    };

    // The GOT entry should have changed (printf address patched in)
    assert_ne!(
        got_before, got_after,
        "GOT entry should be patched after chained fixup application"
    );

    // The patched value should be a real address (non-zero, reasonable)
    assert!(got_after != 0, "patched GOT entry should be non-zero");
}

// ── Protection tests ───────────────────────────────────────────────

#[test]
fn protect_after_fixups() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();
    let resolver = default_stub_resolver();

    apply_chained_fixups(&image, &parsed, &data, &resolver).unwrap();

    // Tighten permissions
    let result = image.protect();
    assert!(
        result.is_ok(),
        "mprotect should succeed: {:?}",
        result.err()
    );
}

// ── Stub resolver integration ──────────────────────────────────────

#[test]
fn stub_resolver_resolves_printf_to_valid_address() {
    let resolver = default_stub_resolver();
    let addr = resolver.resolve("_printf").unwrap();

    // The address should be in a reasonable range (> 4GB, typical for macOS
    // shared cache region)
    assert!(
        addr > 0x1_0000_0000,
        "printf should be in high address space: {addr:#x}"
    );
}

// ── Controlled entry tests ─────────────────────────────────────────

#[test]
fn compute_entry_address() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    let image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();

    // Should be able to get __TEXT base
    let text_base = image.text_base();
    assert!(text_base.is_ok(), "should find __TEXT segment");

    let base = text_base.unwrap();
    assert!(!base.is_null(), "__TEXT base should be non-null");

    // Entry offset from parsed
    if let Some(macho_types::EntryPoint::Main { entry_offset, .. }) = &parsed.entry {
        let entry_addr = unsafe { base.add(*entry_offset as usize) };
        assert!(!entry_addr.is_null(), "entry address should be non-null");
        assert!(
            entry_addr as u64 > base as u64,
            "entry should be after __TEXT base"
        );
    }
}

// ── Drop safety ────────────────────────────────────────────────────

#[test]
fn mapped_image_drops_cleanly() {
    let Some(data) = read_fixture("simple_cli/app") else {
        return;
    };
    let parsed = parse(&data).unwrap();
    let plan = MappingPlan::from_parsed(&parsed);

    // Create and immediately drop — should not panic or leak
    {
        let _image = MappedImage::map(&plan, &data, default_mapper(), default_unwind()).unwrap();
        // Drop at end of scope, munmap called
    }
}

// ── Multiple fixture mapping ───────────────────────────────────────

#[test]
fn map_all_fixtures_without_panic() {
    let fixtures = [
        "simple_cli/app",
        "dylib_chain/app",
        "dylib_chain/libchaina.dylib",
        "dylib_chain/libchainb.dylib",
        "framework_style/app",
    ];

    for fixture in &fixtures {
        let Some(data) = read_fixture(fixture) else {
            continue;
        };
        let Ok(parsed) = parse(&data) else { continue };
        let plan = MappingPlan::from_parsed(&parsed);

        let result = MappedImage::map(&plan, &data, default_mapper(), default_unwind());
        assert!(
            result.is_ok(),
            "failed to map {fixture}: {:?}",
            result.err()
        );

        let image = result.unwrap();
        assert!(
            image.segment("__TEXT").is_some(),
            "{fixture} should have __TEXT"
        );
    }
}

fn synthetic_region(name: &str, vmaddr: u64, vmsize: u64, filesize: u64) -> macho_map::MapRegion {
    use macho_types::segment::VmProt;
    macho_map::MapRegion {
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
fn out_of_order_segments_share_a_page_without_extending_beyond_it() {
    use macho_types::segment::VmProt;
    let mapper = default_mapper();
    let page = mapper.page_size();
    let mut text = synthetic_region("text", 8192 + 7, 8, 1);
    text.protection |= VmProt::EXECUTE;
    let plan = MappingPlan {
        regions: vec![text, synthetic_region("first", 8192, 7, 1)],
    };
    let image = MappedImage::map(&plan, &[42], mapper, default_unwind()).unwrap();
    assert_eq!(image.total_mapped_size(), page);
    assert_eq!(image.segment("text").unwrap().size, page - 7);
    assert!(image.segment_ptr_mut("text", (page - 7) as u64).is_none());
    image.protect_executable().unwrap();
    image.protect().unwrap();
}
