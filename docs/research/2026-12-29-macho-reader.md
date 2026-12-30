# Shared Mach-O reader qualification

**Decision** — Adopt [object 0.41.1](https://docs.rs/crate/object/0.41.1) for the low-level format reader. Keep policy and owned reports in the consumer. This checkpoint covers Burdettie OS on Linux x86-64 with Rust 1.93.0. It does not authorize a Darling runtime change.

See [local development timings and the opt-in Linux resolver experiment](2026-12-30-macho-development.md) for the follow-up measurements.

## Controls

| Source | Revision | Local evidence |
|---|---|---|
| [Burdettie OS](https://github.com/burdettadam/burdettie-os) | b457afc211aeb01ecddea64ff4e9d7a26761aec3 | Original parser and serialized reports |
| [Darling fork](https://github.com/burdettadam/darling) | a1d7b526fbac2305b0b2522687cc354aa699b844 | Original host FAT test, 36 PASS lines |
| [Darling upstream](https://github.com/darlinghq/darling) | b5b53ab20bcf5f932767c114ec07e41d3942bd45 | Original host FAT test, 73 PASS lines |

The C controls were compiled independently from tests/mldr/fat_slice.c and src/startup/mldr/fat_slice.c with the latter directory on the include path. No C code or fixtures were imported into the Rust crate. Both controls exercised their original implementation. They do not establish ABI parity with Rust.

A complete pinned rootless Darling run remains open. No installed Darling runtime was available. See the [runtime investigation](2026-11-25-darling-runtime.md) and [ADR 0004](../adr/0004-linux-integration-boundaries.md). Establish the complete upstream control before adopting a runtime change. No sudo branch, installed guest software, or privileged launch was used here.

## Selection evidence and maintenance

- The [core crate](../../crates/burdettie-macho-core) uses object with read_core, macho and unaligned only. The locked normal graph adds object and uses the existing memchr 2.8.0. Object is MIT or Apache-2.0. Its source is unmodified. Recheck [upstream](https://github.com/gimli-rs/object), feature resolution, license notices and both byte orders on updates.
- [Goblin 0.10.7](https://docs.rs/crate/goblin/0.10.7) was built outside the workspace with defaults off and mach32 and mach64 enabled. Its Mach-O graph uses scroll, derive machinery, plain and log. Its FatArch uses 32-bit extents. It remains a useful independent reference for common formats. It is absent from the shipped graph.
- On the same two source-built thin files, object and goblin agreed on raw CPU, subtype and command bytes. ARM64 gave 0x0100000c, 0, 1384. x86-64 gave 0x01000007, 3, 1448. FAT32 architecture counts, CPU, offsets and sizes also agreed. The local comparison used Zig 0.13's macOS targets and the two builds of fixtures/fat_binary/main.c, wrapped at 16 KiB boundaries. The comparison harness used the available Rust 1.101.0 toolchain. All workspace qualification used the pinned Rust 1.93.0.
- A 10,000-iteration release smoke run for each thin file measured about 0.3 ms total for object header and command framing versus 77–138 ms for goblin's broader MachO parse. These operations do different work. Do not infer a startup speedup or a general parser ranking from them. The decision rests on narrower APIs, 64-bit universal records, dependency cost and borrowing.
- Object supplies the record layouts, safe POD views, thin header and command iterators, segments, sections and nlist tables. The adapter handles swapped FAT fields, separate prefix and backing lengths, checked ranges, ordered candidates and diagnostics. Retire swapped normalization if upstream offers matching semantics. Keep the fork's forced/preference/native/fallback tie rules and upstream PPC ranking and runnable checks in consumer tests. An ordinal rank can encode a reverse index for last-match behavior.
- The old manual header, two segment and section readers, symbol cursor, FAT field reader and duplicate selection passes have been removed. The owned adapter still handles specialized commands and names. New metadata views, policies and tests increase overall source size. There is no cross-project deletion yet.

## Reproduction and limits

The original Linux run required generated fixtures. Compile simple_cli, constructor_test and tlv_basic as ARM64 Mach-O objects with Zig cc and link with the Darwin flavor of LLD, the Zig libSystem stub, macOS 13 minimum and chained fixups. Place each app under its fixture directory. Use the two-slice file described above as fat_binary/app. The relocation tests require a compiler accepting the Darwin arm64 target. The local test wrapper translated cc -c -arch arm64 to Zig cc -target aarch64-macos -c. Generated files remain outside the commit.

```sh
cargo test --locked -p burdettie-macho-core -p macho-parse -p macho-types -p macho-map -p macho-objc -p macho-resolve -p macho-shared-cache -- --nocapture
cargo test --locked --release -p burdettie-macho-core
cargo check --locked -p macho-exec -p macho-inspect -p macho-runtime -p macho-run-plan -p macho-diff
cargo check --locked -p macho-parse --target aarch64-unknown-linux-gnu
cargo check --locked -p macho-parse --target i686-unknown-linux-gnu
cargo clippy --locked -p burdettie-macho-core --all-targets -- -D warnings
cargo clippy --locked -p macho-parse --lib --no-deps -- -D warnings
cargo package --locked --offline -p burdettie-macho-core
```

The seven-package test run reported 544 passed and zero failed. Some existing tests return early for unavailable inputs, including Objective-C, dylib and macOS system fixtures. The Linux host ls is ELF. The corrected test checks rejection of ELF and uses slice-relative symbol offsets on Mach-O hosts. The nine new synthetic tests are unconditional. AArch64 and i686 results are compile checks only. PowerPC coverage is synthetic big-endian metadata. Specialized fixup and relocation paths are not qualified for every guest byte order.

Serializing parse_auto with both ARM64 and x86-64 preferences on simple_cli, constructor_test, the universal fixture and both constituent thin binaries produced ten byte-identical reports against the baseline (91,368 bytes including line endings). The packaged archive was unpacked outside the workspace and consumed offline from an independent Cargo project. That project selected each architecture from a 48-byte prefix, then read sections from the full slice. No package was published.

Before a future Darling trial, verify the full rootless control, profile-specific selector parity and lifetime rules with a private adapter. Preserve signing, address placement, mapping, server state, emulation and dyld ownership in Darling. Structural decode success is never execution admission.

## Host-only follow-up

The [private static library](../../crates/burdettie-macho-ffi) and the [isolated Darling trial](https://github.com/burdettadam/darling/tree/work/macho-rust-adapter) exercise the next stages at the host boundary. The runtime qualification gate above remains open. The fork trial starts at a1d7b526fbac2305b0b2522687cc354aa699b844. No sudo-swap commits or Apple binaries are inputs.

The safe core owns structural validation and arithmetic. The OS mapper reuses checked image spans and protection intervals. Its executor now rejects file overrun, a copy larger than the destination and address wrap before allocating. It handles unsorted segments and partial first pages. The former per-page ordered map and separate executable-only protection loop have been removed. The host ABI borrows caller storage, has no heap and links neither macho-exec nor the Burdettie OS application. The C consumer still performs admission, CPU routing, mapping, protection, sealing and handoff.

### Local evidence

| Check | Observation |
|---|---|
| Seven-package command above, with ARM64 fixtures and a two-architecture FAT file | 549 passing test results. The 11 unconditional core tests also passed in release. Existing fixture-dependent tests can still return early. |
| Executor on Linux x86-64 | 124 passing with native x86-64 fixtures and 6 interpreter tests with ARM64 fixtures. Both the base and the branch fail if the native entry test directly calls an ARM64 fixture on x86-64. |
| Executor on GNU/Linux AArch64 via QEMU user mode | 133 passing with ARM64 fixtures. This includes three architecture-specific tests. |
| Parser, map and private archive | Cargo check completed for i686 and AArch64 GNU/Linux. Core packaged and verified offline. Clippy with warnings denied passed for the core and archive. |
| C boundary | The standalone C test passed on Linux x86-64. See the corrected AArch64 check below. The host C harness also passed ASan and UBSan with leak detection disabled in the traced environment. The Rust archive was built in release mode without sanitizer instrumentation. |
| Compiled inputs | The ABI returned matching command offsets and CPU metadata on eight locally built thin executables and libraries. |
| Darling host checks | Fork FAT selection and the i386 loader retained the original 36 and 24 PASS lines. Applying only the decoder substitution to upstream b34b3337345d2c201ef5319df749b111e5f036dc in a temporary checkout preserved its 73 PASS lines, including PowerPC policy. |

For the original executor checks before universal test inputs, use the source files in simple_cli, constructor_test and dylib_chain. Cross-compile with Zig 0.13 cc at -O0, then link using LLD's Darwin flavor for macOS 13, chained fixups, ad hoc signatures and the Zig libSystem stub. Follow the install names and runpaths in scripts/build_fixtures.sh. On Linux x86-64 build those three fixture sets as x86-64 for `cargo test --locked -p macho-exec -- --skip interpreted_`. Rebuild them as ARM64 for `cargo test --locked -p macho-exec --test entry_tests -- interpreted_` and for the complete AArch64 run. Keep generated binaries outside version control. A static musl environment cannot stand in for the GNU dynamic-symbol tests.

### Independent qualification after the first adapter trial

Run [the Linux checks](../../scripts/qualify_macho_reader.sh) from a checkout with the workspace and private archive dependencies cached. The script uses locked, offline Cargo builds and a C11 compiler. It runs 33 unconditional tests and links the optimized C probe against a fresh release archive. It needs no built Mach-O fixture, Apple SDK, installed guest or Darling checkout. The Linux protection test needs a readable /proc/self/maps.

```sh
scripts/qualify_macho_reader.sh
cargo clippy --locked --offline -p burdettie-macho-core --all-targets -- -D warnings
(cd crates/burdettie-macho-ffi && cargo clippy --locked --offline --all-targets -- -D warnings)
```

`Image::loader_span` now performs the complete structural pass in the safe core. The v1 adapter translates errors and publishes offsets only after the full pass succeeds. Guest CPU selection, executable admission, placement and interpretation of thread state stay with the consumer. The ABI and normal dependency graph are unchanged.

The new kernel permission check found that the executor left whole gaps between segments writable after fixups. Final protection now includes the entire reservation with zero initial rights in the interval union. Covered pages still receive their declared union. The separate pre-constructor pass is unchanged. The test checks every copied and zero-filled byte and reads back kernel permissions before, between and after the two passes. It does not execute the mapped test bytes.

| Local check | Evidence |
|---|---|
| Rust 1.93.0 on Linux x86-64 | 552 passing results across the seven packages above, 14 core tests in release, 131 executor results. The existing broader suites can return early for missing optional fixtures. The standalone checks have no such dependency. The core packaged and verified offline. |
| LLVM 19 comparison | 9 source-built universal files, 18 slices, 64 segments and 284 commands agreed. Compare llvm-lipo architecture order and byte-identical extracted slices, llvm-readobj header and segment fields, llvm-objdump command sizes and cumulative offsets. Recombine the separate LIB64 capability from llvm-objdump with the subtype printed by llvm-readobj. |
| AArch64 Linux, QEMU system emulation | Each kernel passed 134 executor and 14 core tests plus GNU and musl C probes. The guests reported 4096 and 16384 bytes on Debian 6.12.117 and 65536 bytes on Ubuntu 6.8.0-31. These were kernel page sizes, with no page-size overrides. |
| Legacy Linux, QEMU user emulation | On each of i686 and big-endian PowerPC, 14 release core tests, 3 shared parser tests, 3 raw ABI tests and the release C probe passed. This exercises host word size and byte order. It does not qualify Darling CPU emulation. |
| Boundary checks | Miri with strict provenance passed the 14 core and 3 raw ABI tests on nightly-2026-02-20. The C11 probe passed with ASan and UBSan against an ASan-instrumented Rust archive on x86-64. Leak detection was disabled. |
| Android | Cargo check passed for the core, parser, map and private archive on aarch64-linux-android and x86_64-linux-android. See the later Android cross-check for Bionic linkage and static execution. |

For the larger executor run, build thin x86-64 and ARM64 copies from the repository sources in simple_cli, constructor_test, return42, process_info, dylib_chain and weak_dylib. Use the earlier Zig and LLD settings, link return42 with entry _main, and preserve the install names, weak dependency and runpaths in scripts/build_fixtures.sh. Combine each matching pair using `llvm-lipo -create` at its normal fixture path. Run `cargo test --locked --offline -p macho-exec -- --test-threads=1`. The tests now select a thin slice before applying file offsets and verify its CPU before native or interpreted entry. A deliberately mismatched thin ARM64 input on x86-64 stopped at the assertion before native entry. Use separate thin inputs for the seven-package parser run.

Two build details affected qualification. Zig 0.13 with -O2 defined NDEBUG and removed the original C assertions. Discard the earlier optimized ARM C probe result. The harness now undefines NDEBUG, and the rebuilt probes retain all five ABI functions on all four Linux architectures. On 32-bit PowerPC, link the GCC remainder helper ahead of the archive (`-Wl,-u,__umoddi3 -lgcc` with GCC 14). The GNU toolchain passed. An alternative Zig object using the older BSS PLT crashed with LLD. The same source passed with `-msecure-plt` and LLD. No substitute unwinder or ABI shim was added.

### Darling crash isolation

The host comparison used [the isolated adapter revision](https://github.com/burdettadam/darling/commit/4a01fb9c684c55b8303cc1aacc2eedd1778c2a4f) and local archive builds. Both settings produced the same hostlib32 indeterminate-pointer executable (SHA-256 `3cfb1455adc503df96af108f1faa7ed04169bf08904d85eec7cc8c397f970a07`). Both failed with SIGSEGV on the restricted host. A one-byte `process_vm_readv` from the current process into its own buffer returned EPERM. In a diagnostic copy, the first valid high-address structure reached the test callback as its low 32 bits. The original callback dereferences that value. The test's initial unmapped-address check also treats any read error as an unmapped address.

In a local x86-64 Debian 6.12.117 VM the self-read succeeded and the unchanged executable passed. Both compat32 configurations also passed there with IA32 support and /bin/sh. On the host, 28 other CTest cases passed separately with the adapter off and on, including the X11 layout probe using Clang and Xlib headers. The ARM64-only `mldr_apple_vector` test passed in the ARM guests. This is split host coverage. For a future Darling-side fix, distinguish an unavailable self-read from an unmapped address and fail the conversion cleanly before the callback. A test preflight alone would leave the runtime case unresolved. The blocked syscall is evidence of an environment constraint. The specific rule responsible was not identified.

The ARM mapping tests exercise x86-64 subpage images on large-page hosts. Without x86-64 guest support, both builds refused seven such cases. With `DARLING_EMU_GUEST_X86_64=1`, the C control and local Rust adapter passed on all three kernels. These tests exercise loader mappings and metadata only. No Darling source, dependency pin, execution lifecycle, server or emulator backend was changed in this qualification.

### Burdettie runtime and reader follow-up

The control for this pass is [ca8c2bd](https://github.com/burdettadam/burdettie-os/commit/ca8c2bd7efff68c53ee5ed5621ba294da0ce1a90). This pass did not change the Darling checkout or its dependency pin. All builds, tests and emulated boots ran locally.

| Reproducer | Control | Candidate |
|---|---|---|
| Alternate interpreted and native launches twice in one process, with one two-slice file | On x86-64 the native route received ARM64 and rejected the image | The interpreter returned 37 and native execution returned 42 in both rounds |
| Compare each of the 18 thin inputs above with its universal slice | Even after removing the banner, all 18 full reports differed in exports, 16 in fixups and 16 in indirect symbols | All 18 pairs are byte-identical in both JSON modes and parse directly as JSON |
| Native x86-64 return42 built with normal unwind metadata | SIGSEGV inside libgcc registration, before entry | Both thin and universal inputs return 42 across repeated launches |
| Objective-C minimal fixture on x86-64 with LLD chained fixups | Class lookup failed when a file-backed address was offset by the image base again | The fixture registered Answer, called value and printed 42 |

`macho-parse::parse_auto_with_slice` returns metadata together with the borrowed bytes that define its file offsets. A shared loader uses the existing native or ARM64 interpreter CPU rule. For a given CPU, the cache checks a digest of the complete file after every provider read. The miss path computes it once, selects once and retains only the selected image. Each caller still evaluates admission. The typestate loader permits cross-architecture inspection and checks all images before native initializers. ObjC metadata retains its relative interpretation when file-backed and now accepts an already mapped address as a fallback. This does not establish support for every pointer format or authenticated pointer.

#### Linux unwind registration

A diagnostic backtrace for the unmodified x86-64 fixture reached `__register_frame_info_bases` through `LinuxUnwindRegistry::register`. LLVM showed a 24-byte common information entry (CIE) with no frame description entry (FDE) or separate terminator. Rebuilding the same source without unwind metadata removed the failure on the control. The Linux registration interface gets a pointer with no length. See [GCC's end-of-table check](https://gnu.googlesource.com/gcc/+/a7bdb519ace49050d2c59c78829edfb216afef64/libgcc/unwind-dw2-fde.h#173).

The executor bounds the sections to their mapped segments. The Linux backend uses [gimli 0.32.3](https://docs.rs/gimli/0.32.3/gimli/read/struct.EhFrame.html) to walk the bounded records and resolve FDE references. It skips tables without function entries and provides an explicit zero length after nonempty tables. Replacement, removal and drop now deregister the owned storage without separate pointer bookkeeping or manual Send/Sync implementations. A local probe ran 1,000 registration, replacement, removal and drop cycles with generated tables with and without terminators. Exception propagation and relocation of copied PC-relative records remain unqualified.

Only platform-linux adds gimli, dual licensed MIT or Apache-2.0, with defaults off and the read feature. This adds one locked package and no transitive dependencies. The private host archive still links only the core, object and memchr as Rust dependencies. Across the 16 changed production Rust files, excluding inline test modules, blank lines and line comments, the count fell from 4,346 to 4,247. Source tests, the Android script and documentation add lines overall.

#### Independent checks

Run the earlier fixture-free reader command first. The additional checks below cover the CLI regression, address handling, Linux unwind tables, admission and the child process that alternates CPU routes. The native fixture suite is separate.

```sh
cargo test --locked --offline -p platform-linux --lib
cargo test --locked --offline -p macho-objc --test detection_and_metadata_tests class_list_accepts
cargo test --locked --offline --release -p macho-inspect
BURDETTIE_DOMAIN_REWRITE=0 cargo test --locked --offline --release -p macho-runtime \
    --lib --test runtime_admission_tests --test runtime_exit_lifecycle_tests -- --test-threads=1
```

The release runtime count was 104 across 62 library, 21 admission, 14 execution, one lifecycle and six typestate results. To reproduce the selected execution checks, use the x86-64 thin corpus at the fixture paths, including the simple_cli and constructor_test aliases, and the two-slice fat_binary/app. Build objc_minimal/main.m with Zig's Objective-C headers, non-ARC and blocks, and link with LLD and a local link-only libobjc stub for the fixture imports. No Apple runtime is needed. Include `--test typestate_tests --test runtime_exec_tests` before the argument separator. After the separator add `--skip runtime_tlv_basic --skip runtime_framework_style --skip runtime_dispatch_test --skip runtime_cf_bridging --skip runtime_struct_return`. Those seven cases were outside the generated corpus. Verify fixture presence as some tests return early.

The updated shared reader suite passed under emulated ARM64, i686 and big-endian PowerPC. Both Linux unwind unit tests passed on x86-64 and under ARM64 emulation. The six changed crates passed Clippy on Linux with the repository's lint settings. The final rerun reported 553 passing results across the seven packages, 132 executor results on x86-64 and 135 under ARM64 emulation, six CLI tests and 33 fixture-free reader checks plus the release C probe. The suites overlap. Optional fixtures can be absent in the broad suites.

#### Android boundary

[The offline Android script](../../scripts/qualify_macho_android.sh) checks the parser, mapper and resolver, links the Rust C archive against static and dynamic Bionic and inspects each ELF. NDK r29 (29.0.14206865), API 35 produced four probes retaining all five functions with 16 KiB LOAD alignment. Static probes must have neither an interpreter nor dynamic dependencies. Dynamic probes must name `/system/bin/linker64`, `libc.so` and `libdl.so`. Swapping the roles failed inspection in both directions on each architecture.

The same binaries ran locally in network-disabled QEMU system guests with Linux 6.12.117 and a minimal initramfs. For each row, the static control and the dynamic executable exited zero. Both check Bionic's page size against the kernel auxiliary vector and plan a partial page and anonymous suffix. A separate invocation of the matching `linker64 --list` on the dynamic probe found both libraries inside the runtime APEX. Omitting libdl.so made dynamic launch fail with a missing-library diagnostic and left the static control passing.

| Guest architecture | Kernel page size | Runtime providing the linker and libraries |
|---|---:|---|
| x86-64 | 4 KiB | [AOSP runtime prebuilt](https://android.googlesource.com/platform/prebuilts/runtime/+/refs/heads/main/mainline/runtime/apex/) with Git blob `8763cb7be08e9490ea38865a282b7ec643390ce5` |
| AArch64 | 4 and 16 KiB | [AOSP automated test device image](https://dl.google.com/android/repository/sys-img/aosp_atd/sys-img2-3.xml) `arm64-v8a-36_r01.zip`, build BE2A.250530.027, runtime APEX SHA-256 `cfbc255e641cbafd33912b4d6eb69d4b7f99883ccb36c7fe76e158ec44f180c5` |

For reproduction, extract the runtime APEX read-only. Preserve `/apex/com.android.runtime/bin/linker64` and the matching `lib64/bionic` directory. Link `/system/bin/linker64` to that interpreter and set the probe directory's default linker search path to the Bionic directory. Use a fresh guest for the missing-library control. No Android system image or library is part of this repository.

The earlier AOSP ARM64 runtime blob `26a7749e9b232184112897144c97128073776f2a` has 4 KiB LOAD alignment. It passed on 4 KiB and faulted on 16 KiB, including when invoking the linker directly. Replacing only the runtime with the 16 KiB-aligned test device files above allowed the unchanged probe to run. Check the entire loader and library set before attributing a failure to the archive. These tests exercise the Bionic ABI. Full Android startup, application packaging, mapping policy and physical devices remain open.

#### Local measurements

The release comparison used Rust 1.93.0, Linux 6.18.64, 4 KiB pages and one logical CPU of a Xeon Platinum 8573C. A small external Rust driver linked each revision's default-feature macho-runtime release library. It timed config creation and either `Loader::parse` or a full Burdettie call to `Runtime::load_and_run` or `load_and_run_interpreted`. Execution included reset for reuse, asserted one loaded image and required exit 42. Domain rewriting was off. Process creation and the external driver were outside the timer. Kernel file caches stayed warm.

Three randomized trials each used 48 fresh processes per revision and workload after three warm-up pairs. Each process made 25 calls. The first measured the empty process cache, the next four warmed it and the final 20 measured reuse. Pooled results below have 144 first calls and 2,880 warm calls per row and revision. The time columns give median / p95 / median absolute deviation in microseconds. RSS is median peak KiB from wait4.

| Workload | First call, control | First call, candidate | Warm, control | Warm, candidate | RSS, control to candidate |
|---|---:|---:|---:|---:|---:|
| Thin x86-64 parse | 283 / 2,839 / 59 | 254 / 2,532 / 47 | 8.64 / 21.16 / 0.05 | 8.55 / 15.43 / 0.05 | 4,628 to 4,512 |
| Native x86-64, no unwind tables | 7,839 / 36,637 / 2,217 | 8,335 / 33,697 / 2,147 | 179.63 / 1,789 / 46.63 | 171.66 / 1,776 / 41.18 | 10,652 to 10,608 |
| Universal, ARM64 interpreter | 8,805 / 33,994 / 2,205 | 8,195 / 34,300 / 2,327 | 369.08 / 2,569 / 113.64 | 354.93 / 2,647 / 105.32 | 11,696 to 11,648 |
| Universal, native x86-64 | Wrong CPU | 7,901 / 26,047 / 2,003 | Wrong CPU | 210.48 / 1,922 / 52.20 | Candidate 10,518 |

The native paired row used the same return42 source with `-fno-unwind-tables -fno-asynchronous-unwind-tables` on both sides because the normal control crashed. Its first-call median increased 6.3%. A separate balanced repeat used 160 randomized pairs each on logical CPUs 1 and 6, one call per fresh process. Median paired candidate/control ratios were 1.022 and 0.996. The respective 95% bootstrap intervals were 0.947–1.102 and 0.967–1.062 (2,000 resamples). Both include a 5% slowdown. Warm p95 also varied substantially across trials. Keep the performance gate open.

Separate allocation-counting builds wrapped Rust's system allocator. A warm thin parse fell from 11 requests for 18,112 bytes to 10 for 9,248. An interpreted warm launch of the 33,440-byte universal file fell from 277 requests for 1,497,910 bytes to 275 for 1,464,462. These are cumulative requested bytes per call. The stripped driver grew by 1,024 bytes to 24,748,592 with unchanged ELF library requirements.

For a separate C ABI measurement, the input was the two-slice simple_cli, with its ARM64 metadata already in memory. On each trial, discard 20 batches and measure 201 batches of 5,000 calls with the thread CPU clock. Across the three trials the median per operation ranged from 12–20 ns for candidates plus ARM64 choice, 420–1,867 ns for inspection and 143–639 ns for three layouts plus the protection union. These figures exclude I/O and mapping syscalls. They do not measure Darling startup.

| Source-built input | SHA-256 |
|---|---|
| Thin x86-64 return42 | `824b66b1826362dfb344b47999d5590aa7e406234a6b6558100511da8311170d` |
| Native comparison without unwind tables | `55dcb8879d4d09845362b642a4ace5bb0b62cae735b384411d0ec69d489d9b23` |
| Universal return42 | `b40fd3f483b4def72188d731d969306240de6ea246b61e5795f0a2e3ad109bc0` |
| Universal simple_cli | `a147b22da011409b89928fb16da093a86adf216114f39d0d2590ba619c86b5fa` |

### Burdettie chained-fixup consolidation

The control is [5b7361e9](https://github.com/burdettadam/burdettie-os/commit/5b7361e9f87f59b6f41aac53d63c81b5a051ecaf). This stage concerns Burdettie's own consumers. Dynamic linking remains outside the shared no-std reader and the v1 C ABI. Darling retains its dyld, loader, server integration, execution lifetime and CPU backends.

- [macho-parse](../../crates/macho-parse/src/fixups/chained.rs) uses [object's chained-fixup reader](https://docs.rs/object/0.41.1/object/read/macho/struct.DyldChainedFixups.html) directly with the same three features as the core. The lockfile gains one dependency edge and no packages. Only project types cross crate boundaries. The checked reader borrows the selected thin image and keeps one replayable iterator per affected segment. It validates the whole chain before exposing a plan. The existing inspection API collects actual binds and unslid rebase targets, including multiple starts on one page. Its `page_offset` remains segment-relative. A malformed chain yields an empty chained report. Use `read_chained_fixups` for an explicit error.
- [macho-resolve](../../crates/macho-resolve/src/bind.rs) reads imports without walking the pointers. A stripped image can supply weak flags and signed dylib ordinals through that table. Pointer ordinals index the table and differ from library ordinals. Classic opcodes and the nlist fallback remain available.
- [macho-exec](../../crates/macho-exec/src/fixup/chained/mod.rs) preflights all destinations against the actual reservation, virtual address and source range. It replays the plan over immutable file bytes, combines inline and table addends, resolves symbols and performs one unaligned store per pointer. Its weak, trap, C++ thunk and ARM64e policies remain local. The registry skips the old throwaway inspection pass. Removing the duplicate import parser and unsafe chain reader helped reduce the three crates’ source by 248 lines across the 11 files changed for chained fixups (511 added, 759 deleted).

The execution path accepts little-endian 64-bit userland formats 2 and 6, plus ARM64 formats 1, 9 and 12. Shared-cache format 13, kernel formats and unsupported image classes produce a checked error. A malformed chained command cannot silently select classic execution. Classic legacy handling is unchanged. Cross-host parser tests do not qualify legacy guest execution or native ARM64e behavior.

#### Independent checks for this stage

Run `scripts/qualify_macho_reader.sh` without a fixture build. The synthetic image has a segment with no chains and two starts on the first page of the following segment. It covers all three import encodings, signed addends, special ordinals, repeated application, weak misses, incomplete tables and a bad final pointer. Failure of the final pointer leaves both the resolver and earlier destinations untouched. No test executes the synthetic bytes.

For the independent comparison, run `llvm-objdump-19 --macho --chained-fixups --dyld-info` and `macho-inspect --json-full --cpu <arch>` on the same thin files. Compare ordered kinds and addresses using segment vmaddr plus the report offset. Compare rebase targets directly. For a bind, index LLVM's import table by the reported pointer ordinal and check the symbol and effective addend against LLVM's dyld listing. The corpus adds the x86-64 Objective-C example and four source-built pointer arrays to the 18 thin cases above. Use both architectures and N of 1 and 4096, a static integer initialized to 42, and an array of N volatile pointers to that integer. The entry point checks every pointer before returning the last value. Compile with Zig 0.13 cc at -O1 without stack protection, sanitizers or unwind tables, then link with the same LLD Darwin target, `-fixup_chains -e _main` and no system library.

The other 20 inputs are paired x86-64 and ARM64 builds of objc_classes, objc_category, objc_foundation, protocol_basics, tlv_basic, dispatch_test, framework_style, its MyFramework library, struct_return and cf_bridging. All inputs came from repository or synthetic source. Local declarations and link-only text stubs supplied missing framework interfaces. There is no private Apple code, SDK, binary corpus or replacement runtime in this change. The generated examples establish behavior for these builds only.

| Independent comparison | Result |
|---|---|
| Ordered chained sites against LLVM 19 | 43/43 thin images matched, including 8,474 rebases and 233 binds. Only the two empty cases matched on the control. |
| Other fields of the full JSON report against the control | Identical on all 43 after removing the chained list |
| Thin versus universal slice using llvm-lipo | 42/42 byte-identical in each JSON mode. Only the minimal x86-64 Objective-C case lacked an ARM64 peer. |
| GNU Linux system guests, networking disabled | Seven mapping, four chain and one TLV test passed per guest. x86-64 used 4 KiB. ARM64 used 4, 16 and 64 KiB. |
| GNU Linux user-mode emulation | All seven shared reader and chain tests passed on each of ARM64, i686 and big-endian PowerPC. |

The fixture-free command reported 43 passing Rust tests and a passing optimized C program on x86-64. The broader suites overlap. The seven-package run reported 558 passes including four optional checks that skipped unavailable host inputs. Three relocatable-file cases were rerun with Clang targeting arm64-apple-macos13, verifying the objects were actually built. The executor reported 135 passes on x86-64 and 137 under ARM64 emulation. Six release CLI tests passed.

#### Runtime regressions exposed by the expanded corpus

Build the seven execution cases excluded in the earlier run, using x86-64 thin images and the framework's versioned directory with its symlinks. Use the same release command above with both execution and typestate tests and remove all skip filters. Check the fixture paths in the output with `--nocapture`. The run passed all 111 results across the five selected suites including all 21 execution tests. This covers the Burdettie runtime on x86-64 Linux.

- The previous thread-local variable (TLV) fixture could print a zero counter and exit successfully. The x86-64 Unix Rust thunk now preserves all seven extra integer registers specified by [LLVM's Darwin TLS convention](https://github.com/llvm/llvm-project/blob/llvmorg-19.1.7/llvm/lib/Target/X86/X86CallingConv.td#L1161). The fixture checks the values and printed `counter=43 flag=1`.
- The x86-64 Objective-C trampoline looked up a method using the hidden structure result buffer as the receiver. Ordinary, Super and Super2 calls now share one argument frame and select the correct receiver slot. The assembly also built as a Mach-O object with Clang. A Rust regression exercises all six scalar and structure-return paths.
- Even after the rectangle returned correctly, `NSStringFromRect` printed unrelated register values. Passing the existing C-layout CGRect as one Rust argument lets the compiler implement the platform ABI. The strengthened fixture failed twice on the old formatter and passed both cases with `{{10, 20}, {300, 400}}`.

```sh
cargo test --locked --offline -p objc-runtime --lib -- --test-threads=1
cargo test --locked --offline --release -p cf-lite --lib nsvalue::tests -- --test-threads=1
```

The Objective-C library reported 220 passes and one existing ignored abort test. All 17 selected NSValue tests passed. The tests rely on process-global state, so run them serially. The affected crates passed Linux Clippy with the repository lint flags. The x86-64 fixture runs leave native ARM64 and translated Objective-C behavior open.

The earlier ARM64 object report mislabeled both GOT relocations. The [object-file follow-up](#object-file-relocations) below records the corrected decoder and independent comparison.

#### Cost of preflight and replay

Use the same x86-64 release driver and domain setting as above. For each pointer density and run length, pin to logical CPU 1, warm up with three pairs and randomize the order of the two builds within each of 40 further pairs. For first-call timings, take one launch per fresh process. For reuse, run 101 launches in one process, discard the first five and take the median of the last 96. Every launch includes reset, one image and an exit-code check for 42. Times below are medians across processes in microseconds. The baseline is 5b7361e9.

| Pointers | First, baseline | First, candidate | Warm, baseline | Warm, candidate | Warm Rust allocation bytes, baseline to candidate |
|---:|---:|---:|---:|---:|---:|
| 1 | 7,121 | 7,387 | 156.56 | 158.84 | 378,990 to 379,278 |
| 4,096 | 6,084 | 6,347 | 248.95 | 343.63 | 412,534 to 412,342 |

The dense workload exposes the cost of validating every pointer and replaying the upstream iterator. The dense median rose 38.0% on reuse, close to the 37.1% rise measured before the two callback fixes. The final median paired candidate/control ratio was 1.376 with a 95% bootstrap interval of 1.343–1.463 (2,000 resamples). For one pointer the paired ratio was 1.008 with an interval of 0.952–1.039. The initial implementation stored one record per pointer and requested 739,478 bytes on the dense warm launch. Keeping a cursor per affected segment avoids that growth. These totals count bytes requested through Rust's allocator during a separate instrumented run. They do not measure peak live memory. Both ARM64 array sizes also returned 42 under Burdettie's interpreter.

First-launch measurements vary with scheduling. Keep the preflight guarantee and measure representative workloads before changing defaults. This synthetic experiment measures Burdettie, with no Darling launch in the timing path.

### Reusing validated sites and reporting relocatable objects

The control for this stage is [8f66cfa](https://github.com/burdettadam/burdettie-os/commit/8f66cfafff4b346ffe37a66d61b03dee544171a6). Work stays in Burdettie OS. The shared `no_std` archive, v1 C ABI, Darling pin and execution backends are unchanged.

#### Replay lifetime

[The runtime](../../crates/macho-runtime/src/parse_cache.rs) keeps a [fixup cache](../../crates/macho-exec/src/fixup/chained/mod.rs) with each parse, including the CPU selected for universal files. Every load still reads the source, checks the full-file digest and runs admission. The registry matches **both** original Arc allocations. Weak references retain the original allocation identities. Mismatched bytes or metadata always take the checked reader path.

1. Stream the first use. The visited bit controls allocation only.
2. On reuse, record the checked site descriptors and segment indices while applying the plan. Publish the complete result through `OnceLock` only after success.
3. For the same immutable input, replay the unslid sites. Preflight all destination segments against the new mapping, read the import table, resolve every symbol and apply the current slide. Retain no mapped pointer, resolved address or guest state.

The 256 KiB limit covers the two arrays per image. Empty and larger plans keep streaming. This caps the additional data per entry. The existing parse cache has no global eviction limit. The standalone executor API still streams unless the caller supplies a cache. A regression holds three mappings live, gives each a distinct resolver result and checks that changing either input prevents reuse. Separate tests cover changes to the unselected slice, a same-size file replacement and distinct native and interpreter CPUs.

A Linux unit test checks that a failed preflight leaves the cache empty while recording and prevents all resolver calls on a later cache hit.

#### Launch and memory measurements

Repeat the x86-64 release driver above with the revision before full validation (5b7361e9), the checked streaming reader (8f66cfa) and this revision. For each scenario, randomize all three builds in each of three warmup rounds and 40 measured rounds on logical CPU 1. Take the median of launches 6 through 101 in each process. The new distinct-target input uses a volatile pointer array, with entry `i` pointing to `data[(i * 103) % 4096]`. It verifies all 4,096 addresses before returning 42.

| Synthetic input | 5b7361e9, µs | 8f66cfa, µs | Replay, µs | Median paired replay / 8f66cfa (95% interval) |
|---|---:|---:|---:|---:|
| 1 pointer | 171.70 | 164.43 | 161.89 | 1.002 (0.954–1.060) |
| 4,096 pointers, same target | 254.11 | 360.49 | 246.34 | 0.695 (0.661–0.718) |
| 4,096 pointers, distinct targets | 234.10 | 332.25 | 226.00 | 0.688 (0.654–0.707) |

Times are medians across processes. The last column takes a ratio within each round, then summarizes those ratios with 2,000 bootstrap resamples. For 4,096 pointers to one target, the paired ratio versus 5b7361e9 was 0.971 (0.944–1.011). The earlier 38% warm regression disappeared in these dense synthetic workloads. One pointer showed little change.

An instrumented run with distinct targets requested 120 more bytes on first use. The second launch requested 571,964 bytes versus 408,116 with streaming, including 163,840 bytes of sites and one eight-byte segment index. Subsequent launches requested 407,732 bytes each. At 8,192 sites the plan exceeded the cap and both versions requested 441,156 bytes on reuse. These are cumulative Rust allocation requests per launch. They exclude allocator overhead and do not measure resident memory.

First launch remains open. In the 40-round sample the distinct-target median rose from 8.13 to 9.80 ms. Repeat with just 8f66cfa and replay in randomized order, four warmup pairs and 140 measured pairs per CPU and workload. Each process performs one launch. The paired wall-time ratios were as follows.

| 4,096 pointers | CPU 1 (95% interval) | CPU 6 (95% interval) |
|---|---:|---:|
| Same target | 0.978 (0.906–1.048) | 1.047 (1.010–1.092) |
| Distinct targets | 1.035 (0.966–1.102) | 0.991 (0.939–1.063) |

The large first-launch difference did not reproduce consistently. One repeat still measured a 4.7% slowdown. Measure representative applications and cold launches on native targets before changing any Darling defaults. No Darling process ran in the benchmark.

#### Object-file relocations

[The section reader](../../crates/macho-parse/src/relocations.rs) now uses the locked `object` crate's typed relocation slices, byte-order handling and regular and scattered record accessors. The target CPU selects the upstream constants. No extra package or feature is required. The original ARM64 GOT pair now reports `Arm64GotLoadPage21` and `Arm64GotLoadPageoff12`. PowerPC, i386, ARM, ARM64_32 and x86-64 have separate encodings. Unassigned codes preserve their raw value.

Rust callers of the old CPU-blind conversion should use `macho_parse::relocations::relocation_type(cpu, code)`. New `Relocation` literals require `scattered_value`, normally `None`. Existing JSON without the field still reads, and ordinary rows omit it. A scattered entry carries its target in that field and sets `symbol_index` to zero. The CLI displays its target. The public enum gained variants, so exhaustive matches may need updates.

For independent verification, compile a C translation unit referencing an external integer, an external function, a static volatile integer and pointers to both external symbols. Use Clang 21 at `-O1 -c` targeting arm64-apple-macos13, x86_64-apple-macos13, i386-apple-macos10.8, armv7-apple-ios9 and arm64_32-apple-watchos6. Include the original ARM64 reproducer. Compare `llvm-readobj-19 --relocations --expand-relocs` to `macho-inspect --json-full` in order, matching section, offset, CPU-specific kind, PC-relative flag, length, external flag and symbol index, section ordinal or scattered value. Confirm labels with `--relocs`. The control agreed on 6/45 entries. The new reader agreed on 45/45. The Linux suite replaces the previous silent compiler skips with synthetic records, including unaligned tables, truncation and big-endian PowerPC.

#### Platform coverage

These overlapping local checks use Rust 1.93.0 and locked dependencies. The system guests ran under QEMU with networking disabled. No runner or device service was used.

| Check | Results |
|---|---|
| Fixture-free reader script | 48 Rust results plus the release C probe |
| Seven parser and mapping packages | 543 reported passes including four host-dependent early returns |
| Executor with generated universal inputs | 137 passed on x86-64 and 139 under ARM64 user-mode emulation |
| Selected x86-64 runtime and CLI release suites | 111 and 6 passed |
| Linked Mach-O reports | All 43 full reports unchanged, with 8,474 rebases and 233 binds matching LLVM. All 42 universal slices matched their thin images in each JSON mode. |
| Shared reader, chained fixups and section relocations | 11 passed per target under ARM64, i686 and big-endian PowerPC GNU user-mode emulation |
| GNU/Linux system guests | 144 passed on x86-64 with 4 KiB pages and 146 per ARM64 guest with 4, 16 and 64 KiB pages |
| Android Bionic in minimal Linux guests | 36 Rust tests and two C probes per guest on x86-64 with 4 KiB pages and ARM64 with 4 and 16 KiB pages |

The GNU system runs include the executor library and its mapping, entry, compact unwind, registry and loader suites plus the three parser targets. The synthetic-only checks require no Apple runtime. All generated object files and runtime libraries remained outside the commit.

[The optional Android bundle](../../crates/burdettie-macho-ffi/README.md#android-cross-check-on-linux) uses NDK r29, API 35 and the runtime files in [Android boundary](#android-boundary). Each Rust test executable requests the Android linker and has at least 16 KiB LOAD alignment. Both C probes per target were byte-identical to the previous build. The staged x86-64 runner ran under dash. The ARM64 guests invoked the staged executables directly, including the exact resolver case. All three runs used Android's dynamic linker for the dynamic binaries. This leaves physical hardware, Android shell integration, package installation and app policy unverified.

### Decision

Keep the adapter opt-in. The host experiments do not establish complete guest execution, a Darling startup-time result, backend parity or native large-page support. Retain the C reference path until the matching rootless runtime, native ARM64 and legacy execution tests pass. Independent changes can then be proposed for FAT decoding, command validation and page planning in that order. Shared-cache adoption, Android application support and changes to Darling’s execution lifecycle are outside this trial.
