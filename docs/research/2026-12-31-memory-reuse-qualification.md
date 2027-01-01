# Unix memory reuse implementation and qualification

Branch base: work/macho-reader-consolidation at
e52532b75cc39f544f00fbca2499743da39c8f6e. The profiling-only changes were
not included. The prior architecture decision is recorded on
[work/runtime-profiling](https://github.com/burdettadam/burdettie-os/blob/work/runtime-profiling/docs/research/2026-12-31-macho-memory-reuse.md).

- `platform-unix` owns the shared mapper; existing Linux and Darwin public
  mapper names re-export the same Unix implementation on their native host.
  No change to MemoryMapper, Mach-O plan, Darling FFI or mldr. Existing
  libc dependencies remain for unrelated platform services.
- Use the existing rustix 1.1.6 lock entry. OS-specific file backing remains
  Linux-only. The second commit fixes backing size stability and propagates
  errors before publishing a mapping; the legacy fallback is limited to an
  unavailable kernel interface.
- Local Linux x86-64, Rust 1.95.0, with the exact platform crate source and
  matching subset of the workspace lock: 27 platform-core tests and five
  platform-unix tests passed. Tests check zeroed mappings, independent
  subrange permissions (Linux proc maps), restoration, unmapping,
  invalid mapping length, and fixed-size backing. Focused Clippy passed.
  Full workspace offline resolution stopped at uncached env_logger.
  Native Darwin/ARM64 and full runtime/guest qualification remain pending.
  No executable mapping tests were run.
- Re-evaluated odsek 0.1.0 (MIT OR Apache-2.0, MSRV 1.70, no runtime
  dependencies) using its actual published source, with default features
  disabled. A no_std prototype folded arbitrary ranges by combining one
  interval with a canonical borrowed stream via binary union. It matched
  the active core oracle on 520 deterministic generated inputs (0–64 ranges)
  and explicit empty, zero-mask, nested, high-bit, malformed, capacity and
  u64-boundary cases. The prototype used two 128-entry interval buffers,
  converted endpoints, coalesced equal bits and had to enforce a 64-input
  bound; the independent Burdettie mapper is not limited to that bound.
  These costs are not justified by replacing the current small, unbounded
  streaming helper. Do not add odsek to production; no change to planner
  or FFI. This was a local functional comparison, not a speed benchmark
  or proof of allocator-free C ABI execution.
- Keep the earlier profiling-only optimization separate. No new optimization
  until full qualification. No paid runners or CI jobs started.

Provenance: existing project source, published open-source crate APIs and
synthetic local tests; no private Apple code or binaries.
