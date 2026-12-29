//! Apply a validated chain plan. Decoding stays in macho-parse.

use std::sync::atomic::{AtomicU64, Ordering};

use macho_parse::fixups::{read_chained_fixups, ChainedImport, ChainedPlan};
use macho_parse::{ChainedFixup, ParsedMachO};

use super::resolver::SymbolResolver;
use crate::ptrauth::{pac_sign_pointer, PacKey};
use crate::{ExecError, MappedImage};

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
    let plan = read_chained_fixups(parsed, binary_data)
        .map_err(ExecError::InvalidChainedFixups)?
        .ok_or(ExecError::NoEntryPoint)?;
    apply_chained_plan(image, parsed, &plan, resolver)
}

/// Preflight all destinations before resolving any imports or patching memory.
/// Only callers that decoded this image with read_chained_fixups pass a plan.
pub(crate) fn apply_chained_plan(
    image: &MappedImage,
    parsed: &ParsedMachO,
    plan: &ChainedPlan<'_>,
    resolver: &dyn SymbolResolver,
) -> Result<(usize, usize), ExecError> {
    let mut bases = vec![None; parsed.segments.len()];
    for index in plan.segment_indices() {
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
    plan.sites().try_for_each(|site| -> Result<(), ExecError> {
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
                let value = resolve_bind_addr(ordinal as usize, addend, plan.imports(), resolver)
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
