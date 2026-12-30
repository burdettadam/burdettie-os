//! Apply a validated chain plan. Decoding stays in macho-parse.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use macho_parse::fixups::{
    read_chained_fixups, read_chained_imports, ChainedImport, ChainedPlan, ChainedSite,
};
use macho_parse::{ChainedFixup, ParsedMachO};

use super::resolver::SymbolResolver;
use crate::ptrauth::{pac_sign_pointer, PacKey};
use crate::{ExecError, LoadedImage, MappedImage};

// ── Unresolved-bind trap ────────────────────────────────────────────
//
// When a symbol bind cannot be resolved, we write the address of
// `unresolved_bind_trap` into the GOT slot instead of leaving the raw
// chained-fixup metadata.  This converts hard SIGSEGV / SIGBUS crashes
// into a deterministic log + abort that names the call site.

/// Counter of how many unresolved-bind GOT slots have been written.
static UNRESOLVED_BIND_COUNT: AtomicU64 = AtomicU64::new(0);

/// Record that an unresolved bind slot was installed.
pub(crate) fn note_unresolved_bind() {
    UNRESOLVED_BIND_COUNT.fetch_add(1, Ordering::Relaxed);
}

/// Trap function installed in every GOT slot whose symbol could not be
/// resolved.  When guest code calls through such a slot it lands here
/// instead of crashing on a garbage pointer.
extern "C" fn unresolved_bind_trap() -> u64 {
    log::error!(
        "FATAL: guest code called an unresolved symbol (bind trap hit, \
         {} unresolved slots total)",
        UNRESOLVED_BIND_COUNT.load(Ordering::Relaxed),
    );
    // Return 0 rather than aborting — many callers check for NULL and
    // this lets execution continue when possible.
    0
}

/// Address of the trap function, suitable for writing into GOT slots.
fn trap_addr() -> u64 {
    unresolved_bind_trap as *const () as u64
}

/// Public accessor for the trap address, used by classic bind paths.
pub fn unresolved_bind_trap_addr() -> u64 {
    trap_addr()
}

/// Apply chained fixups to a mapped image.
///
/// Returns (rebase_count, bind_count).
pub fn apply_chained_fixups(
    image: &MappedImage,
    parsed: &ParsedMachO,
    binary_data: &[u8],
    resolver: &dyn SymbolResolver,
) -> Result<(usize, usize), ExecError> {
    apply_chains(image, parsed, binary_data, resolver, None)?.ok_or(ExecError::NoEntryPoint)
}

/// Optional replay storage for one immutable parse and its selected thin bytes.
/// Cache hits still resolve imports and validate the current mapping on every
/// launch. No host address or resolver result survives the launch.
pub struct ChainedFixupCache {
    parsed: Weak<ParsedMachO>,
    data: Weak<[u8]>,
    visited: AtomicBool,
    replay: OnceLock<Replay>,
}

struct Replay {
    segments: Box<[usize]>,
    sites: Box<[ChainedSite]>,
}

// Bound the per-image overhead. Larger plans keep the streaming path.
const MAX_REPLAY_BYTES: usize = 256 * 1024;

impl ChainedFixupCache {
    pub fn new(parsed: &Arc<ParsedMachO>, data: &Arc<[u8]>) -> Self {
        Self {
            parsed: Arc::downgrade(parsed),
            data: Arc::downgrade(data),
            visited: AtomicBool::new(false),
            replay: OnceLock::new(),
        }
    }

    // Both weak references prevent allocation reuse even after the inputs drop.
    fn matches(&self, loaded: &LoadedImage) -> bool {
        std::ptr::eq(self.parsed.as_ptr(), Arc::as_ptr(&loaded.parsed))
            && std::ptr::eq(self.data.as_ptr(), Arc::as_ptr(&loaded.data))
    }

    fn should_record(&self, plan: &ChainedPlan<'_>) -> bool {
        // The bit is a performance hint only. OnceLock publishes the data.
        if !self.visited.swap(true, Ordering::Relaxed) || plan.site_count() == 0 {
            return false;
        }
        let segments = plan
            .segment_indices()
            .count()
            .saturating_mul(size_of::<usize>());
        plan.site_count() <= MAX_REPLAY_BYTES.saturating_sub(segments) / size_of::<ChainedSite>()
    }
}

pub(crate) fn apply_registered_chains(
    loaded: &LoadedImage,
    resolver: &dyn SymbolResolver,
    cache: Option<&ChainedFixupCache>,
) -> Result<Option<(usize, usize)>, ExecError> {
    apply_chains(
        &loaded.image,
        &loaded.parsed,
        &loaded.data,
        resolver,
        cache.filter(|c| c.matches(loaded)),
    )
}

fn apply_chains(
    image: &MappedImage,
    parsed: &ParsedMachO,
    data: &[u8],
    resolver: &dyn SymbolResolver,
    cache: Option<&ChainedFixupCache>,
) -> Result<Option<(usize, usize)>, ExecError> {
    if let Some(replay) = cache.and_then(|c| c.replay.get()) {
        let imports = read_chained_imports(parsed, data)
            .map_err(ExecError::InvalidChainedFixups)?
            .ok_or(ExecError::NoEntryPoint)?;
        return apply_sites(
            image,
            parsed,
            replay.segments.iter().copied(),
            replay.sites.iter().copied().map(Ok),
            &imports,
            resolver,
        )
        .map(Some);
    }

    let Some(plan) = read_chained_fixups(parsed, data).map_err(ExecError::InvalidChainedFixups)?
    else {
        return Ok(None);
    };
    let record = cache.filter(|c| c.should_record(&plan));
    let counts = if let Some(cache) = record {
        let mut sites = Vec::with_capacity(plan.site_count());
        let counts = apply_sites(
            image,
            parsed,
            plan.segment_indices(),
            plan.sites().inspect(|entry| {
                if let Ok(site) = entry {
                    sites.push(*site);
                }
            }),
            plan.imports(),
            resolver,
        )?;
        let _ = cache.replay.set(Replay {
            segments: plan.segment_indices().collect(),
            sites: sites.into_boxed_slice(),
        });
        counts
    } else {
        apply_sites(
            image,
            parsed,
            plan.segment_indices(),
            plan.sites(),
            plan.imports(),
            resolver,
        )?
    };
    Ok(Some(counts))
}

/// Preflight every destination against this launch's reservation before
/// resolving any symbol or writing a slot, even when reusing validated sites.
fn apply_sites(
    image: &MappedImage,
    parsed: &ParsedMachO,
    indices: impl Iterator<Item = usize>,
    mut sites: impl Iterator<Item = Result<ChainedSite, macho_parse::ParseError>>,
    imports: &[ChainedImport<'_>],
    resolver: &dyn SymbolResolver,
) -> Result<(usize, usize), ExecError> {
    let mut bases = vec![None; parsed.segments.len()];
    for index in indices {
        let base = image.file_backed_base(&parsed.segments[index]).ok_or(
            ExecError::FixupSegmentOutOfRange {
                index,
                count: image.segments.len(),
            },
        )?;
        bases[index] = Some(base);
    }

    let mut rebases = 0;
    let mut binds = 0;
    // Let the iterator consume each segment in one inner loop.
    sites.try_for_each(|site| -> Result<(), ExecError> {
        let site = site.map_err(ExecError::InvalidChainedFixups)?;
        let (index, offset, mut value) = match site.fixup {
            ChainedFixup::Rebase {
                segment_index,
                page_offset,
                target,
            } => {
                rebases += 1;
                (
                    segment_index,
                    page_offset,
                    target.wrapping_add_signed(image.slide),
                )
            }
            ChainedFixup::Bind {
                segment_index,
                page_offset,
                ordinal,
                addend,
            } => {
                binds += 1;
                let value = resolve_bind_addr(ordinal as usize, addend, imports, resolver)
                    .unwrap_or_else(|| {
                        note_unresolved_bind();
                        trap_addr()
                    });
                (segment_index, page_offset, value)
            }
        };
        let base = bases[index].ok_or(ExecError::FixupSegmentOutOfRange {
            index,
            count: image.segments.len(),
        })?;
        let slot = base.wrapping_add(offset as usize).cast::<u64>();
        if let Some(auth) = site.auth {
            // SAFETY: use the same resolved value and destination as the plain write.
            value = unsafe {
                pac_sign_pointer(
                    value,
                    PacKey::from_bits(auth.key.into()),
                    slot as u64,
                    auth.diversity,
                    auth.addr_diversity,
                )
            };
        }
        // SAFETY: preflight covered all eight bytes inside the live writable
        // reservation. Fixups run before final protection. Slots may be unaligned.
        unsafe { slot.write_unaligned(value) };
        Ok(())
    })?;
    Ok((rebases, binds))
}

/// Resolve a chained bind import, returning the address or None.
///
/// For C++ constructor/destructor symbols, the resolved address is wrapped
/// in a thunk that preserves `x0` (`this`) across the call, compensating
/// for the Apple ARM64 vs AAPCS64 ABI difference.
fn resolve_bind_addr(
    ordinal: usize,
    addend: i64,
    imports: &[ChainedImport<'_>],
    resolver: &dyn SymbolResolver,
) -> Option<u64> {
    let import = imports.get(ordinal)?;

    if let Some(addr) = resolver.resolve(&import.name) {
        let final_addr = addr.wrapping_add_signed(addend);
        // On Linux, wrap C++ constructors/destructors so macOS callers
        // that expect `this` returned in x0 don't crash.
        #[cfg(all(target_arch = "aarch64", not(target_os = "macos")))]
        if super::ctor_thunk::is_ctor_or_dtor(&import.name) {
            if let Some(thunk) = super::ctor_thunk::wrap_ctor(final_addr) {
                return Some(thunk);
            }
        }
        Some(final_addr)
    } else if import.weak {
        Some(0)
    } else {
        log::debug!(
            "chained bind: could not resolve import #{ordinal} '{}'",
            import.name
        );
        runtime_diagnostics::emit(runtime_diagnostics::DiagEvent::BindFailed {
            ordinal,
            symbol: import.name.to_string(),
        });
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn failed_preflight_cannot_publish_or_bypass_replay() {
    use std::cell::Cell;

    struct Resolver(Cell<u32>);
    impl SymbolResolver for Resolver {
        fn resolve(&self, _: &str) -> Option<u64> {
            self.0.set(self.0.get() + 1);
            Some(0x2000)
        }
    }

    let data: Arc<[u8]> = macho_fixtures::chained::image().into();
    let parsed = Arc::new(macho_parse::parse(&data).unwrap());
    let cache = ChainedFixupCache::new(&parsed, &data);
    let mut image = MappedImage::map(
        &macho_map::MappingPlan::from_parsed(&parsed),
        &data,
        Arc::new(platform_linux::LinuxMemoryMapper),
        Arc::new(platform_core::unwind::NoopUnwindRegistry),
    )
    .unwrap();
    let resolver = Resolver(Cell::new(0));
    let apply = |image: &MappedImage| apply_chains(image, &parsed, &data, &resolver, Some(&cache));
    let segment = image
        .segments
        .iter()
        .position(|s| s.name == "__DATA")
        .unwrap();
    let full = image.segments[segment].filesize;
    for calls in 1..=2 {
        assert_eq!(apply(&image).unwrap(), Some((2, 1)));
        let recorded = calls == 2;
        assert_eq!(cache.replay.get().is_some(), recorded);

        // Reject the smaller destination both while recording and on a hit.
        image.segments[segment].filesize = full - 8;
        assert!(matches!(
            apply(&image),
            Err(ExecError::FixupSegmentOutOfRange { .. })
        ));
        assert_eq!(resolver.0.get(), calls);
        assert_eq!(cache.replay.get().is_some(), recorded);
        image.segments[segment].filesize = full;
    }
}
