# Mach-O memory reuse decision (2026-12-31)

Status: architecture decision and local API feasibility; production integration not qualified.
Supersedes the optimization-first priority in the core profiling notes.
Preserves the boundaries in [Mach-O reader reuse](2026-12-29-macho-reader.md).

## Ownership

- `object 0.41.1` remains the structural Mach-O/FAT reader. It is not a native loader.
- `burdettie-macho-core` handles checked, pure image layout and protection-run calculations. `burdettie-macho-ffi` accepts caller-owned storage and has a rejecting global allocator. It runs before Darling guest setup. No OS calls, heap allocation or new runtime dependencies belong here.
- Darling's opt-in mldr adapter already calls `bm_protections_v1`; mldr owns admission, mapping, address placement, protection application, copy-page metadata, sealing, lifecycle and DarlingServer/dyld integration. The default C path is unchanged. Do not move these responsibilities into a Rust platform library.
- The independent Burdettie runtime owns its own platform mapping via `platform_core::memory::MemoryMapper` and `macho-exec`'s mapped-image lifetime. Linux and Darwin host backends duplicate mmap, mprotect, munmap, page-size lookup, error conversion and protection translation. This is the first code-removal target.

## Dependency decisions

| Candidate | Decision | Reason |
|---|---|---|
| rustix 1.1.6 (already in workspace lock) | Adopt in Burdettie host platform backend after parity | Typed mmap, mprotect, munmap, page_size, memfd/ftruncate/seal APIs, OwnedFd; raw mapping remains unsafe, supports per-subrange permissions and caller-managed lifetime. Features mm, param, fs. MSRV 1.65; Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT. |
| memmap2 | Do not adopt for execution mapper | File/buffer and mapping-wide permission transitions do not replace mixed-protection image ownership. |
| mmap-rs / region | Not preferred | RAII/typestate or anonymous-map-oriented APIs would require an ownership redesign and additional file-backed mapping glue. region can protect subranges but is not the complete mapper. |
| rangemap / iset / intervalues | Reject for shared FFI | Heap-backed range storage/search, overwrite or arithmetic-value-combination semantics are not this planner's contract. |
| odsek 0.1.0 | Experimental evaluation only | Allocation-free ordered, nonoverlapping tagged interval streams; arbitrary overlapping unsorted N-way input is not a drop-in. A wrapper must eliminate more code than it adds. Audit license, dependencies, supported targets, maintenance and failure handling first. |
| vm-memory / linux-loader | Not suitable | Guest-memory abstraction / Linux kernel executable formats, rather than native Mach-O image mapping. |

The shared protection planner must accept unordered, overlapping half-open u64 intervals, OR all bits (including Darling's internal copy-page flag), preserve zero-right covered spans versus gaps, coalesce adjacent equal masks, handle invalid/empty spans and boundary overflow, and produce exactly the current capacity/error behavior. The contract is no-heap, not just no_std. A dependency is not justified if it needs a custom normalization/composition algorithm as complex as the current implementation. Keep checked Mach-O layout arithmetic and policy rather than substituting generic range insertion.

## Local feasibility evidence

Isolated Cargo project, offline, rustix =1.1.6 with mm/param/fs, on Linux x86-64. Passed: 4096-byte page size, zero-filled anonymous allocation, distinct read-only/no-access subrange permissions verified via /proc/self/maps, unmap, memfd mapping lifetime after OwnedFd closes, shrink seal and rejected truncation with sealing enabled. No executable mapping or guest activity tested. No full workspace nor Darwin-host validation.

Existing Linux mapper requests CLOEXEC without ALLOW_SEALING, ignores F_ADD_SEALS result, and its comment overstates what SHRINK alone guarantees. The probe confirmed the original flags start with SEAL (no further seals can be added). Track this as a separate correctness/authority review; preserve existing mapping policy during the wrapper substitution. Review fallback errors and required seals before changing behavior; do not broaden executable mapping permissions or bypass host policy.

## Milestones, in order

1. On a separate Burdettie branch from the relevant active architecture revision, add the already-locked rustix version to a shared Unix backend. Preserve MemoryMapper and MappedImage lifetime/cleanup behavior; collapse duplicate Linux/Darwin host operations, keep Linux-specific backing policy narrowly isolated. Compare source deleted versus adapter source added; do not merely wrap a wrapper. No changes to Darling C mapping or the FFI dependency graph.
2. Qualify Linux and existing Darwin-host targets (x86-64, arm64 as supported); check page size, anonymous/file backing, zero-fill, mixed subrange protections, errors, mapping cleanup after failures and unload, and feature/lockfile changes. Treat memfd seal/fallback correctness as a separate patch with policy and regression tests. No paid runners.
3. Evaluate a no-heap external interval candidate in a disposable crate, with current planner and deterministic page model as oracles. Test arbitrary overlap/order, zero masks, gaps, duplicate/nested ranges, maximum addresses, capacities, malformed input, and C ABI qualification against the rejecting allocator. If no candidate reduces complexity while preserving all results, retain the small existing helper. Do not introduce a general-purpose heap allocator or duplicate planner in production.
4. Only after consolidation and parity, run existing paired host/guest qualification and realistic startup, dylib, Objective-C and server workloads. Optimize demonstrated bottlenecks in surviving code. Keep Rust opt-in. Preserve the ordered-range optimization on profiling branch as evidence, not a merge requirement; do not promote it until the reuse decision and integrated qualification are complete.

References:
- https://docs.rs/rustix/1.1.6/rustix/mm/
- https://docs.rs/rustix/1.1.6/rustix/fs/
- https://docs.rs/rustix/1.1.6/rustix/param/
- https://docs.rs/memmap2/latest/memmap2/struct.MmapMut.html
- https://docs.rs/mmap-rs/latest/mmap_rs/
- https://docs.rs/region/latest/region/fn.protect.html
- https://docs.rs/rangemap/latest/rangemap/
- https://docs.rs/iset/latest/iset/
- https://docs.rs/intervalues/latest/intervalues/
- https://docs.rs/odsek/latest/odsek/
- https://docs.rs/linux-loader/latest/linux_loader/
- https://man7.org/linux/man-pages/man2/memfd_create.2.html

Provenance: existing repository sources, public crate APIs, Linux manual and a synthetic local mapping probe; no private Apple code or binaries.
