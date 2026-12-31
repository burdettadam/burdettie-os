#!/usr/bin/env bash
# Native Linux loader qualification. Requires Zig, rust-lld and libarchive with gzip.
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -sm)" in
    "Linux x86_64") arch=x86_64 ;;
    "Linux aarch64") arch=arm64 ;;
    *) echo "Requires Linux x86-64 or ARM64" >&2; exit 1 ;;
esac
host=$(rustc -vV | awk '/^host:/ {print $2}')
ld="$(rustc --print sysroot)/lib/rustlib/$host/bin/rust-lld"
out=$(mktemp -d)
trap 'rm -rf -- "$out"' EXIT

for src in fixtures/return42/return42.c crates/macho-runtime/tests/fixtures/archive_roundtrip.c; do
    name=$(basename "$src" .c)
    "${ZIG:-zig}" cc -target "$(uname -m)-macos.13.0" -O1 -Wall -Wextra -Werror \
        -Wno-unused-parameter -fno-stack-protector -fno-sanitize=all \
        -fno-unwind-tables -fno-asynchronous-unwind-tables -c "$src" -o "$out/$name.o"
    "$ld" -flavor darwin -arch "$arch" -adhoc_codesign -platform_version macos 13.0 13.0 \
        -fixup_chains -e _main -undefined dynamic_lookup "$out/$name.o" -o "$out/$name"
done

export MACHO_ARCHIVE_FIXTURES="$out" BURDETTIE_DOMAIN_REWRITE=0
test_args=(--locked --offline --release -p macho-runtime --test archive_roundtrip)
cargo test "${test_args[@]}" -- --ignored
cargo test "${test_args[@]}" --features defer-libarchive -- --ignored
