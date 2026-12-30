#!/usr/bin/env bash
# Compare the source-built fixtures with the macOS host tools.
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/build_fixtures.sh

# Select the executable from this build, even with a custom target directory.
inspector=$(cargo build --locked -p macho-inspect --no-default-features \
    --message-format=json-render-diagnostics | python3 scripts/cargo_artifact.py macho-inspect)
mkdir -p observed
out=$(mktemp -d observed/.comparison.XXXXXX)
trap 'rm -rf -- "$out"' EXIT
errors=0
for fixture in simple_cli dylib_chain constructor_test; do
    binary="fixtures/$fixture/app"
    echo "--- $fixture ---"
    "$inspector" "$binary"
    report="$out/${fixture}_inspect.json"
    "$inspector" --json "$binary" > "$report"
    counts=$(python3 - "$report" <<'PY'
import json
import sys
with open(sys.argv[1]) as source:
    report = json.load(source)
print(*(len(report[key]) for key in ("segments", "dylibs", "commands")))
PY
)
    read -r segments dylibs commands <<< "$counts"
    mv "$report" observed/

    # The executables all have the basename 'app'. Keep their captures separate.
    host="observed/$fixture"
    scripts/collect_host_info.sh "$binary" "$host"
    host_segments=$(awk '$1 == "cmd" && $2 == "LC_SEGMENT_64" {n++} END {print n+0}' "$host/app_otool_l.txt")
    host_commands=$(awk '/^Load command / {n++} END {print n+0}' "$host/app_otool_l.txt")
    host_dylibs=$(awk 'NR > 1 && NF {n++} END {print n+0}' "$host/app_otool_L.txt")
    if [[ "$segments $dylibs $commands" != "$host_segments $host_dylibs $host_commands" ]]; then
        echo "$fixture (segments, dylibs, commands) inspector=($counts) host=($host_segments $host_dylibs $host_commands)" >&2
        errors=$((errors + 1))
    fi
done

for dylib in fixtures/dylib_chain/libchain{a,b}.dylib; do
    "$inspector" "$dylib"
done
if [[ -f fixtures/objc_foundation/app ]]; then
    scripts/collect_host_info.sh fixtures/objc_foundation/app observed/objc_foundation
fi
if (( errors )); then
    echo "$errors fixture comparisons failed" >&2
    exit 1
fi
echo "All fixture comparisons passed"
