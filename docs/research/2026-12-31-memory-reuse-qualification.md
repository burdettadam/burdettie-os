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


## Follow-up qualification (2027-01-01)

Tested candidate `945396a74b940e28a800018e751fd6561048566f` against
the unchanged architecture base `e52532b75cc39f544f00fbca2499743da39c8f6e`.
Full workspace dependency resolution succeeded using Rust 1.93.0 and
`--locked`. All 523 external package entries (including versions,
checksums, and dependency edges) are identical between base and candidate.

- Linux x86-64: 187/187 tests in platform-core, platform-unix, platform-linux,
  macho-exec and the reader core completed successfully with source-built
  fixtures. Rebuilt simple CLI, constructor and return42 as universal
  x86-64/ARM64 fixtures and the three-image dylib chain as x86-64 using
  Zig 0.15.2 and rust-lld. Other native fixture-dependent tests may still
  return early when their inputs are unavailable. Unwind, mapping, native
  entry, interpreter and registry tests exercised the generated inputs.
- Cross-target Cargo check, all targets of the host PAL crates including
  tests: macOS ARM64, macOS x86-64 and Linux ARM64 all passed.
  Cross-target checking does not establish native execution.
- Existing `scripts/qualify_macho_reader.sh`: 50 passing Rust tests
  (some overlap with the first group), and independently linked C ABI
  probe passed using the standalone locked release archive.
- `macho-runtime --test archive_roundtrip --no-default-features`, eager
  and `defer-libarchive` builds: both source-built native tests passed,
  including repeated loading and archive round trips. Debug test profile.
- Darling `work/upstream-sync-20261229` at `3cbc33739fd7583dfb35e1d759a0cebb1e2ba9d3`,
  matching server `8c144e6cef95b11877d531a5973c6901b4e17b23`: paired
  C/Rust host CTest 15/15 passed with the candidate's unchanged FFI.
  No new full private guest installation or VM was available; no guest
  boot qualification or timing claimed.
- Existing [CI run #97](https://github.com/burdettadam/burdettie-os/actions/runs/53112673028)
  on an isolated qualification branch with only the existing CI push
  trigger extended to that branch: native macOS ARM64 full workspace build,
  quickstart fixture inspection and execution passed, fixture build and
  Linux Docker development build passed. Remaining jobs were still
  running at this checkpoint; one existing dependency-check gate failed.
  No package version changes from this candidate. Do not treat the
  workflow as fully green or bypass unrelated required gates.

No paid runners, additional CI jobs, production changes, or runtime
optimization were introduced in this follow-up. The qualification-only
workflow trigger is not part of the candidate and must not be merged.
