#!/usr/bin/env bash
# Build only. Run each probe separately on its intended kernel and user space.
set -euo pipefail
: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to the extracted Linux NDK}"
bin=$(cd "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin" && pwd)
cd "$(dirname "$0")/.."
ffi="$PWD/crates/burdettie-macho-ffi"
out="$ffi/target/android-probes"
mkdir -p "$out"

check_elf() {
    local file=$1 kind=$2 align loads symbols name headers needed
    headers=$("$bin/llvm-readelf" -lW "$file")
    loads=$(awk '$1 == "LOAD" { print $NF }' <<< "$headers")
    needed=$("$bin/llvm-readelf" -dW "$file" | awk '/\(NEEDED\)/ { print $NF }')
    if [[ $kind == dynamic ]]; then
        if [[ $headers != *'Requesting program interpreter: /system/bin/linker64]'* ||
              $needed != *'[libc.so]'* || $needed != *'[libdl.so]'* ]]; then
            echo "Missing 64-bit Android interpreter or Bionic dependencies in $file" >&2
            return 1
        fi
    elif [[ $headers == *'INTERP'* || -n $needed ]]; then
        echo "Unexpected dynamic dependency in static control $file" >&2
        return 1
    fi
    if [[ -z $loads ]]; then echo "Missing LOAD segments in $file" >&2; return 1; fi
    for align in $loads; do
        if (( align < 16384 )); then
            echo "LOAD alignment $align below 16 KiB in $file" >&2
            return 1
        fi
    done
    # Catch an optimized-out assertion harness, even when linking succeeds.
    symbols=$("$bin/llvm-readelf" -Ws "$file" | awk '$4 == "FUNC" && $7 != "UND" { print $8 }')
    for name in is_fat candidates inspect layout protections; do
        grep -Fxq "bm_${name}_v1" <<< "$symbols" || {
            echo "Missing bm_${name}_v1 in $file" >&2
            return 1
        }
    done
}

for target in x86_64-linux-android aarch64-linux-android; do
    cargo check --offline --locked --target "$target" -p macho-parse -p macho-map -p macho-resolve
    cargo build --manifest-path "$ffi/Cargo.toml" --target-dir "$ffi/target" \
        --offline --locked --release --target "$target"
    cc="$bin/${target}35-clang"
    # Resolve compiler helpers from the NDK before scanning Rust's staticlib.
    args=(-std=c11 -O2 -Wall -Wextra -Werror -DNDEBUG -I"$ffi/include" "$ffi/tests/abi.c"
        -Wl,--gc-sections -Wl,--exclude-libs,libburdettie_macho_ffi.a
        "$("$cc" --print-libgcc-file-name)" "$ffi/target/$target/release/libburdettie_macho_ffi.a")
    "$cc" "${args[@]}" -o "$out/abi-$target"
    "$cc" "${args[@]}" -static -o "$out/static-$target"
    check_elf "$out/abi-$target" dynamic
    check_elf "$out/static-$target" static
    echo "$target Bionic probes linked and inspected (execution pending)"
done
echo "Probes in $out"
