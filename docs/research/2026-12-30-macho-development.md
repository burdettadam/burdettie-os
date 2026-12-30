# Mach-O development speed on Linux

Local qualification on x86-64 Linux used Rust 1.93, six Cargo jobs, cached
dependencies, the repository lockfiles and source-built inputs. Measurements
on this shared host describe the workloads below. They do not establish a
Darling launch speedup. Darling consumes the standalone reader archive and
does not use the Burdettie runtime.

## Shorter feedback loops

| Warm workload | Control median | Updated median | Time saved |
| --- | ---: | ---: | ---: |
| Five-file comparison replay | 5.86 s | 0.43 s | 93% |
| Reader qualification including a fresh C link | 5.21 s | 1.80 s | 65% |
| Minimal C program, in-process loader | 129 µs | 54 µs | 58% |

The first two rows each used seven pairs in randomized order after a warmup
pair. The control scripts came from `af445cb`. Times overlap in scope and
should be considered separately.

- [Comparison](../../scripts/run_comparison.sh) builds the [report-only CLI](../HEADLESS_CLI.md)
  once, invokes it eight times and reuses one JSON document per application.
  The Linux replay used the current full CLI for the control, limiting its
  initial workspace build to the CLI package. Both versions used the same
  prebuilt ARM64 simple CLI, constructor and dylib-chain fixtures, including
  both libraries. LLVM's Mach-O objdump supplied the static host observations.
  All three JSON files matched byte for byte in every pair. The same static
  comparisons passed for x86-64. Fixture compilation and successful native
  Darwin execution were outside the timing. The actual script uses the
  macOS SDK and otool. Full workspace validation remains separate.
- [Reader qualification](../../scripts/qualify_macho_reader.sh) lets Cargo
  reuse the standalone release archive. Both paths ran the same 48 Rust tests
  and compiled, linked and ran a new C probe on each invocation. An independent
  empty target directory followed by three repeats yielded identical archive
  digests. The cache does not remove the first build.
- [Performance matrix](../../crates/perf-bench/README.md) compared the default
  shims to explicit `--fixture ... --c-only` on a C main returning zero.
  Twenty randomized pairs used four warmups and 30 measured launches per
  process. The row shows medians of the per-process means. The reduced
  configuration is inappropriate for the Objective-C corpus. Native launch
  returned a format error on Linux, so the matrix correctly reported null
  native time and ratio. Both timings in the table are for the loader.

The full, headless runtime and report-only profiles agreed with the previous
CLI on 116 output comparisons including thin, universal, object and linked
inputs. Another 12 compared synthetic i386, ARMv7, PowerPC and PowerPC64
headers in three output modes. Malformed input was rejected. The default
and headless runtime profiles also executed a local x86-64 C fixture and
returned zero. These checks cover parsing of legacy images only.

The runtime cache now uses the entire typed shim configuration. A local
enumeration distinguished all 4,096 combinations of the 12 flags.
Registration of `_asl_open` was checked in both orders with Darwin stubs
enabled and disabled in the same process.

## Opt-in Linux library experiment

The default resolver still preloads libarchive. With `defer-libarchive` a
permitted, normalized `archive_*` lookup triggers its first open. Both paths
use the same host provider and symbol policy. Cargo features are additive.
Build the experiment in isolation.

```sh
cargo test --locked --offline -p macho-exec --features defer-libarchive --lib --test checked_mapping
cargo build --locked --offline --release -p macho-runtime --features defer-libarchive
```

Each cell below gives the median first-launch time with deferral divided by
the paired eager time. Parentheses show a 95% bootstrap interval from 2,000
resamples. Each workload ran 60 randomized pairs of fresh processes per CPU
after four warmup pairs. A ratio below 1 favors deferral.

| Input | CPU 2 | CPU 6 |
| --- | ---: | ---: |
| Thin C | 0.768 (0.741–0.793) | 0.753 (0.730–0.788) |
| Universal with 4,096 pointers | 0.782 (0.742–0.798) | 0.775 (0.758–0.816) |
| Archive version query | 1.012 (0.967–1.039) | 1.008 (0.998–1.033) |
| Read an empty tar in memory | 1.038 (1.004–1.112) | 1.002 (0.979–1.034) |

Each process ran 15 launches with runtime state reset, permissive test
configuration and domain rewriting disabled. Every launch loaded one image,
registered 2,453 shims and returned the expected 42. The first launch
measurement included the reset and configuration. Process maps confirmed
when libarchive appeared. A mixed sequence also passed. Warm measurements
showed no consistent benefit across CPUs. The archive-read workload showed
a small first-use cost on one CPU.

Keep eager loading as the default. Concurrent calls and a missing library
were covered with a test provider. Indirect dependencies, symbol precedence,
constructor order, real archive users and physical ARM64 Linux still need
qualification. No Darwin, Android, Darling or sudo runtime changes are implied.
