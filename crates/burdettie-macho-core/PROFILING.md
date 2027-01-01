# Mach-O core microbenchmarks

The Darling adapter consumes the small, no_std `burdettie-macho-core` via
`burdettie-macho-ffi`, not the complete Burdettie runtime. This example
calls the shared core directly with synthetic valid metadata; it is not
an FFI or guest execution benchmark.

From the workspace root:

    cargo test --locked -p burdettie-macho-core
    cargo test --locked --manifest-path crates/burdettie-macho-ffi/Cargo.toml
    cargo build --locked --release -p burdettie-macho-core --example reader_profile
    target/release/examples/reader_profile 20000 12 > reader-profile.csv

The CSV retains each sample, in ns per operation, for FAT candidate
enumeration (2/16/64 rows), load command validation/reservation
(1/8/32/64 segments), layout (4/16/64 KiB page sizes) and overlapping
protection ranges (2/16/64 segments). All workloads validate their
expected results before timing; fixture creation and output are outside
the timed regions. Workloads are synthetic and the results do not include
a C entry point, actual mappings or I/O.

For attribution, separately build with debug info and profile using
`perf record --call-graph dwarf -- target/release/examples/reader_profile 100000 12`.
Use perf permissions on a native profiling machine; comparisons require
identical build flags, host/page size, compiler, dependency lock, fixed
iterations, and an unchanged power configuration. Retain raw samples and
compare medians/spread on alternating revisions rather than single runs.
The default example release profile is the workspace's, and may differ
from the adapter static archive flags. Use the Darling paired host
collector for ABI/loader comparisons and the existing private guest
qualification for end-to-end measurements.

Priority: pause new optimization until the [memory reuse decision](../../docs/research/2026-12-31-macho-memory-reuse.md)
is qualified. First remove duplicated host mapping code with rustix and
evaluate allocation-free interval composition. Retain the current measured
optimization as a profiling-branch comparison, not a merge requirement.
Then optimize only measured hotspots in surviving code, without changing
loader policy or removing validation. Extend existing `perf-bench` and
paired host/guest workloads where needed. No paid runners or new automatic CI jobs.

All fixtures are generated from public Mach-O format definitions; no
private Apple code or binaries are needed.

## Ordered protection-range optimization

Local Linux x86-64 container (AMD EPYC 9V74, CPU affinity 3, Rust 1.95.0,
object 0.41.1, memchr 2.8.0, standalone core release profile). Both versions
used the same example and exact FFI dependency versions; source was copied
from the checkout outside the large workspace to avoid unrelated dependencies.
Baseline: `ae2fa5a8bd63cf1e6b05e126042b2d2a3069a3cb`. Candidate: this
ordered interval-sweep change. Three alternating ABBA/BAAB blocks, 20,000
operations per sample and four samples per executable invocation (24 per
variant). Wall-clock timing; no hardware counters.

| Workload | Baseline median (ns/op) | Candidate median (ns/op) | Speedup |
| --- | ---: | ---: | ---: |
| protection_2 | 21.99 | 20.44 | 1.08x |
| protection_16 | 675.73 | 183.15 | 3.69x |
| protection_64 | 11866.42 | 773.77 | 15.34x |

This demonstrates a synthetic ordered-range scaling improvement, not an
end-to-end application speedup. Unordered input uses the original general
sweep; no allocation, new dependency or FFI change. The 8-range threshold
keeps the small-input scan. Overlap-heavy inputs can still require many
comparisons. The new deterministic page-model test checks ordered and
unsorted ranges with gaps, nesting, zero masks, invalid/empty ranges and
maximum end addresses. All 15 core tests, 3 FFI tests and 15 Darling paired
host tests passed. Host-loader timings were noisy across series, so a
whole-loader improvement is not established. Native guest qualification
remains required.

Provenance: existing project source and synthetic interval fixtures; no
private Apple code or binaries used.
