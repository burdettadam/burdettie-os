#!/system/bin/sh
# Run from a staged target directory on a matching Android system.
set -eu
case "$0" in */*) cd "${0%/*}" ;; esac
./static
./abi
for test in loader mapping metadata shared_reader chained relocations macho_map; do
    "./$test" --test-threads=1
done
# Other resolver cases need external Mach-O fixtures. Require an exact match
# because libtest treats a filter that selects no tests as success.
case_name=chained_imports_work_without_nlist_and_preserve_library_ordinals
case "$(./bind_tests --list --exact "$case_name")" in
    "$case_name: test"*) ./bind_tests --test-threads=1 --exact "$case_name" ;;
    *) echo "Missing resolver test $case_name" >&2; exit 1 ;;
esac
