#!/usr/bin/env python3
"""Print the single named file from this Cargo build, including fresh artifacts."""

import json
from pathlib import Path
import sys

name = sys.argv[1]
matches = {
    filename
    for message in map(json.loads, sys.stdin)
    if message["reason"] == "compiler-artifact"
    for filename in message["filenames"]
    if Path(filename).name == name
}
if len(matches) != 1:
    sys.exit(f"Expected one Cargo artifact named {name}, found {len(matches)}")
print(matches.pop())
