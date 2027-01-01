# Ordered Mach-O protection planning experiment

The architecture keeps OS mappings/protection in Darling and uses the Rust
reader for metadata planning. The separate Burdettie platform layer uses
rustix; it is not a Darling execution dependency. This experiment targets
only the shared reader's protection planning, without new dependencies or
changes to FFI.

Ordered inputs of at least eight runs use an allocation-free sweep that
skips expired prefixes and stops at the next future start. Unordered and
short inputs retain the general sweep. The mapping tests compare outputs
against a deterministic page-wise oracle, including overlapping ranges.

## Local microbenchmark

Baseline: 0ad3fb57f7d1126eb38c68de25531b137c8f6b19.
Candidate: ordered sweep. Both use the same example and release settings
with locked dependencies, Rust 1.93.0, CPU 0 affinity, 20,000 operations per
sample, three alternating ABBA/BAAB blocks with four samples per process.
Median nanoseconds per operation:

| Ordered runs | Baseline | Candidate | Ratio |
|---:|---:|---:|---:|
| 2 | 24.20 | 26.13 | 0.93x |
| 16 | 1232.61 | 253.66 | 4.86x |
| 64 | 21759.51 | 960.01 | 22.67x |

The short case has a small observed regression; other unchanged workloads
vary by 0.82–1.08x. These results are synthetic and do not demonstrate
whole-loader or guest speed. Raw samples are in the accompanying CSV.
Rebuild both revisions with the same example via
`cargo +1.93.0 build --locked --release -p burdettie-macho-core --example reader_profile`
and run `taskset -c 0 target/release/examples/reader_profile 20000 4`,
alternating versions.

Local checks: 15 reader tests, 3 standalone FFI unit tests, all 15 paired
Darling host tests. Guest acceptance and full CI remain required before
promotion of this reader change; keep the Rust adapter opt-in.

The paired Darling host fixture control (two ABBA rounds) measured median
paired Rust/C time ratios of 1.109 (selection), 0.980 (thin mapping), and
1.068 (universal mapping). Thin and universal sample ranges straddled
parity; this does not establish an overall loader improvement.
