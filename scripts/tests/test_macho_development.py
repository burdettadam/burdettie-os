"""Exercise the local development scripts without a macOS SDK or a guest."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


SCRIPTS = Path(__file__).resolve().parents[1]


class DevelopmentScripts(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        (self.root / "scripts").mkdir()
        for name in ("cargo_artifact.py", "run_comparison.sh", "collect_host_info.sh", "perf_matrix.sh"):
            shutil.copy2(SCRIPTS / name, self.root / "scripts" / name)
        self.bin = self.root / "bin with spaces"
        self.bin.mkdir()

    def script(self, path, body):
        path.write_text("#!/usr/bin/env bash\nset -eu\n" + body)
        path.chmod(0o755)

    def invoke(self, script, *args, **env):
        return subprocess.run(
            ["bash", self.root / "scripts" / script, *args],
            cwd=self.bin, capture_output=True, text=True, timeout=15,
            env={**os.environ, "PATH": f"{self.bin}:{os.environ['PATH']}",
                 "CARGO_TARGET_DIR": str(self.root / "custom target"), **env},
        )

    def test_artifact_requires_one_matching_path(self):
        for paths in ([], ["/a/lib.a", "/b/lib.a"]):
            message = {"reason": "compiler-artifact", "filenames": paths}
            proc = subprocess.run(
                [sys.executable, SCRIPTS / "cargo_artifact.py", "lib.a"],
                input=json.dumps(message), text=True, capture_output=True, timeout=10,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("Expected one Cargo artifact", proc.stderr)

    def test_comparison_reuses_fresh_reports_and_separate_host_captures(self):
        self.script(self.root / "scripts/build_fixtures.sh", """
for name in simple_cli dylib_chain constructor_test; do
    mkdir -p "fixtures/$name"
    touch "fixtures/$name/app"
done
touch fixtures/dylib_chain/libchain{a,b}.dylib
""")
        self.script(self.bin / "cargo", """
echo "$*" >> builds
cat messages
""")
        (self.root / "messages").write_text(json.dumps({
            "reason": "compiler-artifact", "fresh": True,
            "filenames": [str(self.bin / "macho-inspect")],
        }))
        self.script(self.bin / "macho-inspect", """
echo "$*" >> calls
if [[ "$1" == --json ]]; then
    [[ -z ${FAIL_REPORT:-} ]] || exit 9
    echo '{"segments":[1],"dylibs":[1],"commands":[1,2]}'
fi
""")
        self.script(self.bin / "otool", """
echo "$2:"
case "$1" in
    -l) echo "Load command 0"
        echo "      cmd LC_SEGMENT_64"
        echo "Load command 1" ;;
    -L) echo "    library.dylib"
        if [[ -n ${EXTRA:-} ]]; then echo "    extra.dylib"; fi ;;
esac
""")
        proc = self.invoke("run_comparison.sh")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        builds = (self.root / "builds").read_text().splitlines()
        self.assertEqual(len(builds), 1)
        self.assertIn("--no-default-features", builds[0])
        calls = (self.root / "calls").read_text().splitlines()
        self.assertEqual(len(calls), 8)
        self.assertEqual(sum(call.startswith("--json ") for call in calls), 3)
        for fixture in ("simple_cli", "dylib_chain", "constructor_test"):
            host = self.root / "observed" / fixture / "app_otool_l.txt"
            self.assertIn(f"fixtures/{fixture}/app", host.read_text())
        # A valid document from the previous run must never mask a failure.
        self.assertEqual(self.invoke("run_comparison.sh", FAIL_REPORT="1").returncode, 9)
        mismatch = self.invoke("run_comparison.sh", EXTRA="1")
        self.assertNotEqual(mismatch.returncode, 0)
        self.assertIn("3 fixture comparisons failed", mismatch.stderr)

    def test_matrix_publishes_only_one_successful_sample_set(self):
        self.script(self.bin / "cargo", """
echo "$*" >> calls
echo "guest output"
[[ "$1" == run ]]
[[ "${@: -2:1}" == --json-output ]]
echo '[{"trial":1}]' > "${@: -1}"
exit "${STATUS:-0}"
""")
        args = ("perf_matrix.sh", "--fixture", "one app", "--json")
        proc = self.invoke(*args)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(len((self.root / "calls").read_text().splitlines()), 1)
        self.assertEqual(json.loads(proc.stdout), [{"trial": 1}])
        self.assertIn("guest output", proc.stderr)
        target = self.root / "custom target"
        [saved] = target.glob("perf-matrix-*.json")
        self.assertEqual(saved.read_text(), proc.stdout)
        failure = self.invoke(*args, STATUS="7")
        self.assertEqual(failure.returncode, 7)
        self.assertEqual(failure.stdout, "")
        self.assertEqual(list(target.iterdir()), [saved])


if __name__ == "__main__":
    unittest.main()
