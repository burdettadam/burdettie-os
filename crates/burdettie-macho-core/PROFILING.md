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

Priority after the first measured baseline: scale protection interval
processing, command traversal/validation and universal record scanning.
Only optimize measured hotspots, do not remove error checking or use a
different loader policy. Extend the existing `perf-bench` runtime harness
for broader parser/resolver/mapping/Objective-C/initialization phase
analysis where required. No new dependencies or automatic CI jobs.

All fixtures are generated from public Mach-O format definitions; no
private Apple code or binaries are needed.
