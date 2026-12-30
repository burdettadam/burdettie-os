#!/usr/bin/env bash
# scripts/perf_matrix.sh — Run the performance matrix benchmark suite.
#
# Usage:
#   ./scripts/perf_matrix.sh                  # default (3 iterations, all tools)
#   ./scripts/perf_matrix.sh --json           # JSON output for CI
#   ./scripts/perf_matrix.sh --filter cache   # benchmark only tools matching "cache"
#   ./scripts/perf_matrix.sh --iterations 10  # more iterations for stable results
#
#   ./scripts/perf_matrix.sh --fixture path/to/c-app --c-only   # one trusted C fixture

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$ROOT_DIR"

json=false
needs_corpus=true
for arg in "$@"; do
    case "$arg" in
        --json) json=true ;;
        --fixture|--fixture=*) needs_corpus=false ;;
    esac
done
if [[ "$needs_corpus" == true ]] && ! compgen -G 'corpus/*/app' >/dev/null; then
    echo "Building corpus..." >&2
    bash corpus/build_corpus.sh >&2
fi

run=(cargo run --locked --release -p perf-bench -- "$@")
if [[ "$json" == false ]]; then
    exec "${run[@]}"
fi

# Keep stdout available for a single clean JSON document, even if a guest prints.
target_dir=${CARGO_TARGET_DIR:-target}
mkdir -p "$target_dir"
tmp=$(mktemp "$target_dir/.perf-matrix.XXXXXX")
trap 'rm -f -- "$tmp"' EXIT
"${run[@]}" --json-output "$tmp" >&2
test -s "$tmp"
report="$target_dir/perf-matrix-$(date +%Y%m%d-%H%M%S)-${tmp##*.}.json"
mv "$tmp" "$report"
cat "$report"
echo "JSON results saved to $report" >&2
