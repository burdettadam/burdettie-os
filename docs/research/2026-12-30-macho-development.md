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

## Linux libarchive follow-up

### What changed the opening cost

At `713a7d4` the opt-in mode delayed only `libarchive.so.13` until a
normalized `archive_*` lookup. The original empty-tar first-use result was
1.038 times eager on one CPU and 1.002 on another. A repeat with 120
randomized pairs per CPU gave 1.023 (0.989–1.046) and 1.038 (0.984–1.080).
Both 95% paired bootstrap intervals included 1. An overall slowdown was
inconclusive, but the order and the cost of opening individual libraries
changed consistently.

In a separate trace of 80 pairs per CPU, the archive open moved from fourth
to tenth, after `libacl.so.1`. On this system libarchive also pulls in libacl.
The median explicit ACL open rose from 1.71 to 54.34 µs and from 1.76 to
58.35 µs. A name prefix alone also misses dependencies that programs can
resolve by other names. These timings include loader and filesystem effects
and depend on the installed libraries.

### Loading policy

Keep eager loading by default. Native, interpreter and typestate loaders now
share host setup. The `defer-libarchive` feature on `macho-runtime` lets
standalone Linux images postpone the ordered host group. Eligibility requires
one dynamic symbol table with zero undefined and indirect symbols, no linked
dylibs and no configured library insertion. This is a scheduling hint.
The first permitted host lookup, including a late chained bind, still
initializes the group before resolution. Blocked lookups cannot trigger it.
`StubResolver::new` is eager in both builds. Direct experimental callers
must request `StubResolver::deferred`. Cargo features are additive, so test
the two configurations in separate invocations.

The group is attempted once per process. A missing optional library does
not suppress later opens. Individual resolvers keep their provider's
handles. The typestate timing for `stub_resolver_setup_us` now isolates
resolver construction, excluding the data symbol store. Compare end-to-end
time when moving work between phases.

A universal main initially loaded alone when its dylibs were universal too.
The dependency walker used the thin parser, reported a parse failure and
continued. Linked and inserted libraries now use the same
`parse_auto_with_slice` operation as the main image. Selection follows
the guest CPU, including under interpretation. Segment copies, fixups and
install-name comparisons use the selected bytes. The walker still hashes
the entire dependency file when deciding which paths to expand, and
evaluates each selected image before alias reuse. The generated admission
test puts a denied dependency only in the second slice. All three routes
reach it via normal linking, explicit insertion and environment insertion.

### Default loader improvements

Runtime contexts share immutable shim entries. Registration or reservation
on a clone uses copy-on-write. The cold path reserves for the enabled shim
groups. Exact symbol resolution happens once and disabled performance tracing
avoids building strings.

The simpler table clone also changed heap behavior for a 119,744-byte
universal fixture. In 120 launches the first version incurred about 4,000
minor faults versus 2,750 at baseline and took about 10% longer on repeat
loads. Resetting the initial table capacity did not fix it. Reusing a read
buffer reduced the count to about 2,670 without process-wide allocator
tuning. Each loader thread retains at most 256 KiB of empty buffer capacity
between launches. Linux reads to EOF on every call. Other providers can
keep their existing read policy. All paths still hash the complete file,
including the unselected slices, and repeat admission. Coverage includes
growth, truncation, replacement at equal length, deletion and size limits.

### Release measurements

The first two columns of ratios compare the updated default with the
eager default at `713a7d4`. The final column compares the updated opt-in
build with the updated default. Below 1 means less elapsed time. Each cell
shows CPU 2 and CPU 6 in order. Parentheses give 95% intervals from 2,000
paired bootstrap resamples.

| Input | First launch | Repeat launch | Opt-in first vs updated default |
| --- | ---: | ---: | ---: |
| Read empty tar | 0.952 (0.915–0.973) / 0.969 (0.916–0.993) | 0.848 (0.833–0.866) / 0.858 (0.838–0.877) | 1.049 (1.013–1.094) / 1.020 (0.981–1.053) |
| Gzip round trip | 0.957 (0.941–0.984) / 0.946 (0.909–0.980) | 0.840 (0.764–0.877) / 0.840 (0.804–0.900) | 1.032 (0.996–1.067) / 0.988 (0.962–1.016) |
| No-import C main | 0.961 (0.942–0.983) / 0.968 (0.945–0.995) | 0.825 (0.811–0.846) / 0.826 (0.812–0.843) | 0.624 (0.615–0.635) / 0.633 (0.610–0.653) |
| Universal, 4,096 pointers | 0.970 (0.957–1.000) / 1.000 (0.955–1.035) | 0.909 (0.901–0.919) / 0.937 (0.923–0.948) | 0.660 (0.644–0.678) / 0.652 (0.633–0.686) |
| Archive version | 0.963 (0.929–0.996) / 0.985 (0.952–1.012) | 0.840 (0.824–0.856) / 0.840 (0.829–0.855) | 1.019 (0.977–1.044) / 1.015 (0.989–1.042) |

The local x86-64 harness pinned each series to one CPU with the ARM guests
stopped. Each input used five warmup blocks and 84 measured blocks per CPU.
Each block shuffled four release builds in fresh processes, covering both
revisions and both configurations. The timer included the runtime reset,
permissive configuration and `Runtime::load_and_run`. Domain rewriting and
tracing were off. Each process ran 16 times, checking the exit code and
whether libarchive appeared in its maps. We paired the first launches and,
separately, the within-process medians of launches 6–16. These are medians
of paired ratios. A first launch starts a new process with a warm OS file
cache. The measurements include host library loading and guest work.

Relative to the updated default, deferral reduced first-launch time by
34–38% on the two no-import fixtures. The empty tar took 4.9% longer on
CPU 2 and 2.0% longer on CPU 6, with the latter interval spanning 1. Both
gzip first-use intervals spanned 1. The opt-in build also took 3.8% longer
on repeat gzip loads on CPU 2 (1.008–1.079) with no consistent effect on
CPU 6. The feature remains off by default.

A targeted repeat after other qualification work stopped compared only the
two updated configurations. In 120 fresh pairs per input and CPU the
opt-in/eager first-use ratios for empty tar were 0.997 (0.967–1.046) and
1.004 (0.968–1.030). For gzip they were 1.011 (0.982–1.035) and 0.999
(0.977–1.035). All four repeat-load intervals also spanned 1. The initial
small penalties did not repeat consistently. These results support keeping
the default improvements independent of the experiment.

The default reduced repeat-load time on all five inputs, by 6–18%.
First-load improvements were clearest for the archive workloads and thin C
fixture. First-load intervals for the universal fixture included 1 on both
CPUs, as did the archive version query on CPU 6. This shared-host test
measures Burdettie OS, without a performance claim for Darling.

### ARM64 interpreter on x86-64

A universal fixture built at `-O1` exposed a separate constructor failure.
The compiler emitted a tail branch through the `puts` import stub. The
interpreter treated the final link-register marker as another instruction
address. Integer and full-register host returns now use the same return path
as a guest RET. The optimized constructor and both synthetic return paths
passed after failing before the fix.

On hosts without a native ARM64 JIT, each decoded block previously incurred
a hotness counter update and lookups for compiled functions that could never
exist. Those hosts now skip the dispatch and compile probes. One map entry
lookup also replaces the separate contains and get operations. ARM64 hosts
retain native dispatch, compilation thresholds and the shared instruction
budget. A portable test checks emission into a plain array without executing
generated instructions.

A release microbenchmark timed only `Interpreter::run` after the return fix,
with and without the cache changes. It used X0 = 350,000 and the ARM64 loop
`subs x0, x0, #1`, `b.ne` back one instruction, then `ret`. Each process
checked the zero result, 700,001 guest instructions, two cache misses and
349,999 hits. Six warmup pairs preceded 60 randomized pairs on each CPU.

| Pinned x86-64 CPU | Control median | Updated median | Paired time ratio (95% interval) |
| --- | ---: | ---: | ---: |
| 3 | 18.62 ms | 8.70 ms | 0.462 (0.448–0.474) |
| 7 | 25.98 ms | 11.73 ms | 0.455 (0.447–0.462) |

This measures a tight interpreted branch loop. The native loader timings
above exercise a different path.

### Reproduce the functional checks

From the repository root on Linux x86-64 or ARM64, with the locked crates
cached, Zig, rust-lld and a gzip-capable `libarchive.so.13` installed, run

```sh
scripts/qualify_macho_reader.sh
cargo test --locked --offline -p arm64-translate --lib
cargo test --locked --offline -p macho-exec --features defer-libarchive --lib --test checked_mapping --test host_preload
cargo test --locked --offline -p macho-runtime --features defer-libarchive --lib --test runtime_admission_tests -- --test-threads=1
scripts/qualify_macho_archive.sh
```

The archive script compiles two project-owned Mach-O programs in a temporary
directory. It runs the normally ignored integration test in a fresh process
per configuration. The test alternates a no-import program with an archive
program twice. A constructor calls the version API and writes a marker
before main. The program writes a gzip-compressed USTAR entry in memory,
reads it back and verifies the bytes and end of archive. The test also
checks host visibility, initializer count, image count and exit status.
No Apple SDK or prebuilt guest binary is required.

### ARM64 page layout and qualification

A 64 KiB Linux guest initially faulted in both modes. In the original
16 KiB layout, executable code, import slots and the constructor's writable
marker occupied one host page. The first protection pass made the marker
read-only. A read-only constructor and a separately padded test image both
passed, isolating the failure from library selection.

On large pages the executor can now add leading space inside the private
reservation to put writable data on a host page boundary. It moves the
whole image together, preserves 4 KiB page-relative addressing and keeps
the original reservation for cleanup. Inseparable layouts requiring a
writable executable host page return an unsupported protection error before
guest code runs. The shared reader and its C ABI are unchanged. All final
runs used the original unpadded source fixtures.

- Linux x86-64 ran the release executor, runtime, selected shims and
  benchmark tests, plus platform tests, the two archive runs and the
  independent reader checks (50 Rust cases and a newly linked C probe).
  The real gzip workload also completed 12 measured iterations through
  `perf_matrix.sh`. Native Mach-O launch on Linux was unavailable, so the
  comparison ratio was null. All 509 interpreter tests passed in debug and
  release. A wider executor test run reported 140 passes with universal
  inputs for the C main, CLI, constructors and dylib chain. Some unrelated
  fixture-dependent tests can return early on Linux.
- ARM64 Linux system guests under QEMU with networking disabled each
  passed 915 test cases across configurations on 4, 16 and 64 KiB pages,
  including 509 interpreter cases.
  The full guests allowed child-process tests to relaunch themselves.
  Source-built universal typestate inputs covered return values, constructors, a
  simple CLI, a two-dylib chain and Objective-C dispatch. A separate ARM64
  stdio probe exercised formatted output and the variadic warning path.
- The x86-64 gzip traces matched the original eager order and outcomes for
  10 library opens and 21 host lookups in both updated modes. A concurrent
  provider test covered first use, denied calls, Darwin symbol suffixes and
  an absent library. Separate ARM64 processes with and without libarchive
  confirmed that ACL resolution still worked and archive symbols were
  available only with the library installed.

These counts overlap across configurations. Physical ARM64 performance,
other host library sets, Android and end-to-end Darling execution remain
unmeasured. Keep the Linux experiment opt-in pending broader applications
and host coverage. No Darling, sudo or CI changes are part of this work.
