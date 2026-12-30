# burdettie-macho-ffi

Private v1 host ABI for the Darling loader experiment. Rust consumers should use [burdettie-macho-core](../burdettie-macho-core) directly. The static library has its own workspace and lockfile to keep the OS runtime and its platform dependencies out of the host build. The normal graph is the core reader, object 0.41.1 and memchr 2.8.0. Compare both lockfiles when updating either registry crate.

## Local build and independent check

From this directory on a native 64-bit GNU/Linux host with Rust 1.93 or newer and a C11 compiler, populate the cache once with `cargo fetch --locked`. The build and C test can then run offline.

```sh
cargo test --lib --locked --offline
cargo build --release --locked --offline
cc -std=c11 -Wall -Wextra -Werror -O2 -Iinclude tests/abi.c \
    target/release/libburdettie_macho_ffi.a -Wl,--gc-sections \
    -Wl,--exclude-libs,libburdettie_macho_ffi.a -o target/abi
./target/abi
cargo clippy --all-targets --locked --offline -- -D warnings
```

From the repository root, `scripts/qualify_macho_reader.sh` runs the focused Rust checks and links a new C probe on every invocation. It uses Python 3 to read the exact archive path reported by Cargo. Cargo can reuse the standalone crate's ignored `target` directory. Set `CARGO_TARGET_DIR` to a fresh absolute path to check a clean build of both workspaces.

The C test uses synthetic records with an unaligned FAT64 prefix, a slice above 4 GiB, a big-endian PowerPC image, malformed commands, a caller-owned offset array, copy and direct layouts, and shared permissions. The harness keeps assertions active even with NDEBUG. It checks the mapped segment budget, the 32-bit address ceiling and output sentinels. Run this test against the actual release archive. Rust's unit-test harness links the standard library and cannot exercise the archive's startup constraints.

## Android cross-check on Linux

Install the Rust targets `x86_64-linux-android` and `aarch64-linux-android` and cache the workspace and standalone dependencies. Run from the repository root on x86-64 Linux with an extracted NDK. The local qualification used r29 and API 35.

```sh
ANDROID_NDK_HOME=/path/to/android-ndk-r29 scripts/qualify_macho_android.sh
```

This checks the parser, mapper and resolver and links the C harness to each release archive twice. It checks that all five functions survived optimization and that every ELF load segment has at least 16 KiB alignment. It also verifies the interpreter and Bionic dependencies for the dynamic probe and their absence for the static control. Supplying Clang's compiler runtime before the Rust archive lets the linker satisfy compiler helpers without a substitute unwinder.

The command only builds and inspects files. In `crates/burdettie-macho-ffi/target/android-probes`, run `static-<target>` on a matching Linux kernel to exercise static Bionic. Run `abi-<target>` in matching Android user space to exercise the dynamic linker. Each should exit zero. The Android harness compares the page size from Bionic with the kernel auxiliary vector and checks the resulting partial-page and anonymous ranges. It does not issue guest mapping calls.

For a 16 KiB guest, check the LOAD alignment of the runtime linker and its libraries as well as the probe. Use matching files from one runtime package. See the [guest results and negative control](../../docs/research/2026-12-29-macho-reader.md#android-boundary).

To stage the fixture-free Rust tests alongside both C probes, install Python 3 and run the optional mode from the same directory. It also uses locked, offline Cargo builds.

```sh
ANDROID_NDK_HOME=/path/to/android-ndk-r29 scripts/qualify_macho_android.sh --rust-tests
```

Each target gets a directory under `crates/burdettie-macho-ffi/target/android-probes/` named `x86_64-linux-android` or `aarch64-linux-android`. The script inspects the actual executables selected by Cargo and leaves them on the build host. It does not copy files to a device or start a guest.

On a matching API 35 or newer test system, preserve executable permissions and run `sh ./run.sh` inside the staged directory. The [runner](../../scripts/run_macho_android_tests.sh) runs the static control, dynamic ABI harness, reader, mapping, chained fixup and relocation tests, then selects the fixture-free resolver case by exact name. A missing resolver case or failed test returns a nonzero status. The [local results](../../docs/research/2026-12-29-macho-reader.md#platform-coverage) cover minimal Linux guests with Android runtime libraries. Device, app sandbox and packaging checks remain separate.

## Boundary

Use [the header](include/burdettie_macho.h) from the same checkout as the library. Each entry point accepts borrowed buffers for one call. The caller guarantees valid storage, length, alignment, initialization of inputs, stable input bytes and non-overlap with writable outputs. The ABI checks sizes, counts, nulls, alignment and arithmetic. It cannot validate arbitrary foreign pointers. Discard output after any error.

1. Supply the actual file length and a bounded table prefix. The reader returns up to 64 usable rows in file order, preserving original indices. The consumer chooses a CPU, subtype and fallback policy.
2. After admission, verify the selected row on the descriptor used for mapping. Provide a private copy of the thin header and exactly its command bytes. Supply the selected slice length independently of the buffer length. The safe core checks the entire image with `Image::loader_span`. A successful inspection yields the reservation base and span plus command offsets relative to the first command. The consumer handles executable type, CPU-specific thread state, entry selection and dyld.
3. Choose placement in the host. Supply relocated addresses and the slice's absolute file offset for each layout. The result describes direct or copied pages, zero-fill and whole anonymous pages. For a copy, allocate the entire page range anonymously. For a direct mapping, start the anonymous suffix at `anonymous_start`.
4. Pass nonempty page intervals with consumer-defined bits for the protection union. Provide twice the input count in output capacity. Gaps have no run. A run with zero rights is distinct from a gap. The caller owns all system calls, cleanup and sealing.

The v1 contract limits each image to 64 mapped segments. All ranges are half-open. Segment file bounds apply to the selected slice. Debug-only zero-VM segments and page zero are excluded from the reservation. Acceptance establishes structural eligibility only. The loader retains its signing, execution and emulator decisions.

The reader is safe Rust. Raw pointer conversions, the panic handler and the no-heap policy live in this private archive. The archive uses `no_std` and rejects allocation requests. A panic or attempted infallible heap allocation terminates the process. Expected input errors return statuses. No paths, file descriptors, callbacks, unwind frames, allocator ownership or Rust containers cross the ABI. Do not combine the archive with another Rust runtime without a separate linkage review.
