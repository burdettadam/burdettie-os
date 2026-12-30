#!/usr/bin/env bash
# Run on Linux with the locked crates already cached. No guest, SDK, or built fixtures.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo test --locked --offline -p burdettie-macho-core
cargo test --locked --offline -p macho-map --lib
cargo test --locked --offline -p macho-parse --test shared_reader --test chained --test relocations
cargo test --locked --offline -p macho-resolve --test bind_tests chained_imports
cargo test --locked --offline -p macho-exec --test checked_mapping
cargo test --locked --offline -p macho-exec --lib tlv_thunk_preserves

# A Rust test binary links std. Exercise the standalone no_std archive from C too.
cd crates/burdettie-macho-ffi
cargo test --locked --offline --lib
out=$(mktemp -d)
trap 'rm -rf -- "$out"' EXIT
# Let Cargo recheck the dependency graph and reuse the standalone release
# directory. Always link a fresh C probe against this invocation's archive.
archive=$(cargo build --locked --offline --release --message-format=json-render-diagnostics |
    python3 ../../scripts/cargo_artifact.py libburdettie_macho_ffi.a)
"${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror -DNDEBUG -Iinclude tests/abi.c \
    "$archive" -Wl,--gc-sections \
    -Wl,--exclude-libs,libburdettie_macho_ffi.a -o "$out/abi"
"$out/abi"
echo 'Mach-O C ABI checks passed'
