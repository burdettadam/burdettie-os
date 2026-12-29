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
