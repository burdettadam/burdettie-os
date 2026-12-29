# Shared Mach-O reader qualification

**Decision** — Adopt [object 0.41.1](https://docs.rs/crate/object/0.41.1) for the low-level format reader. Keep policy and owned reports in the consumer. This checkpoint covers Burdettie OS on Linux x86-64 with Rust 1.93.0. It does not authorize a Darling runtime change.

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
| Android | Cargo check passed for the core, parser, map and private archive on aarch64-linux-android and x86_64-linux-android. Bionic linkage, device mappings and execution remain untested. |

For the larger executor run, build thin x86-64 and ARM64 copies from the repository sources in simple_cli, constructor_test, return42, process_info, dylib_chain and weak_dylib. Use the earlier Zig and LLD settings, link return42 with entry _main, and preserve the install names, weak dependency and runpaths in scripts/build_fixtures.sh. Combine each matching pair using `llvm-lipo -create` at its normal fixture path. Run `cargo test --locked --offline -p macho-exec -- --test-threads=1`. The tests now select a thin slice before applying file offsets and verify its CPU before native or interpreted entry. A deliberately mismatched thin ARM64 input on x86-64 stopped at the assertion before native entry. Use separate thin inputs for the seven-package parser run.

Two build details affected qualification. Zig 0.13 with -O2 defined NDEBUG and removed the original C assertions. Discard the earlier optimized ARM C probe result. The harness now undefines NDEBUG, and the rebuilt probes retain all five ABI functions on all four Linux architectures. On 32-bit PowerPC, link the GCC remainder helper ahead of the archive (`-Wl,-u,__umoddi3 -lgcc` with GCC 14). The GNU toolchain passed. An alternative Zig object using the older BSS PLT crashed with LLD. The same source passed with `-msecure-plt` and LLD. No substitute unwinder or ABI shim was added.

### Darling crash isolation

The host comparison used [the isolated adapter revision](https://github.com/burdettadam/darling/commit/4a01fb9c684c55b8303cc1aacc2eedd1778c2a4f) and local archive builds. Both settings produced the same hostlib32 indeterminate-pointer executable (SHA-256 `3cfb1455adc503df96af108f1faa7ed04169bf08904d85eec7cc8c397f970a07`). Both failed with SIGSEGV on the restricted host. A one-byte `process_vm_readv` from the current process into its own buffer returned EPERM. In a diagnostic copy, the first valid high-address structure reached the test callback as its low 32 bits. The original callback dereferences that value. The test's initial unmapped-address check also treats any read error as an unmapped address.

In a local x86-64 Debian 6.12.117 VM the self-read succeeded and the unchanged executable passed. Both compat32 configurations also passed there with IA32 support and /bin/sh. On the host, 28 other CTest cases passed separately with the adapter off and on, including the X11 layout probe using Clang and Xlib headers. The ARM64-only `mldr_apple_vector` test passed in the ARM guests. This is split host coverage. For a future Darling-side fix, distinguish an unavailable self-read from an unmapped address and fail the conversion cleanly before the callback. A test preflight alone would leave the runtime case unresolved. The blocked syscall is evidence of an environment constraint. The specific rule responsible was not identified.

The ARM mapping tests exercise x86-64 subpage images on large-page hosts. Without x86-64 guest support, both builds refused seven such cases. With `DARLING_EMU_GUEST_X86_64=1`, the C control and local Rust adapter passed on all three kernels. These tests exercise loader mappings and metadata only. No Darling source, dependency pin, execution lifecycle, server or emulator backend was changed in this qualification.

### Decision

Keep the adapter opt-in. The host experiments do not establish complete guest execution, a startup-time result, backend parity or native large-page support. Retain the C reference path until the matching rootless runtime, native ARM64 and legacy execution tests pass. Independent changes can then be proposed for FAT decoding, command validation and page planning in that order. Shared-cache adoption, Android support and changes to the execution lifecycle are outside this trial.
