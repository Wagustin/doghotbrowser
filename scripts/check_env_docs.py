#!/usr/bin/env python3
"""Fail when the DOGHOT_* names read by the code and those documented in
docs/CONFIG.md diverge. Run from CI or locally: python3 scripts/check_env_docs.py"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PATTERN = re.compile(rb"DOGHOT_[A-Z0-9_]+")


def names(data):
    return {match.group().decode() for match in PATTERN.finditer(data)}


def main():
    in_code = set()
    for path in sorted((ROOT / "crates").rglob("*.rs")):
        in_code |= names(path.read_bytes())
    in_doc = names((ROOT / "docs" / "CONFIG.md").read_bytes())
    failed = False
    for name in sorted(in_code - in_doc):
        print(f"docs/CONFIG.md is missing {name}")
        failed = True
    for name in sorted(in_doc - in_code):
        print(f"docs/CONFIG.md documents unknown {name}")
        failed = True
    if failed:
        return 1
    print(f"docs/CONFIG.md covers all {len(in_code)} DOGHOT_* names in crates/")
    return 0


if __name__ == "__main__":
    sys.exit(main())