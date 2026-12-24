#!/usr/bin/env python3
"""Fail when a DevTools protocol method or event is named, or the doghot_cdp
crate is used, outside crates/doghotd/src/driver/cdp and crates/doghot-cdp."""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ALLOWED = ("crates/doghotd/src/driver/cdp/", "crates/doghot-cdp/")
DOMAINS = """
Accessibility Animation Audits Autofill BackgroundService BluetoothEmulation
Browser CSS CacheStorage Cast Console DOM DOMDebugger DOMSnapshot DOMStorage
Debugger DeviceAccess DeviceOrientation Emulation EventBreakpoints Extensions
FedCm Fetch FileSystem HeadlessExperimental HeapProfiler IO IndexedDB Input
Inspector LayerTree Log Media Memory Network Overlay PWA Page Performance
PerformanceTimeline Preload Profiler Runtime Schema Security ServiceWorker
Storage SystemInfo Target Tethering Tracing WebAudio WebAuthn
""".split()
PATTERN = re.compile(rf"\b(?:{'|'.join(DOMAINS)})\.[a-z]\w*|\bdoghot_cdp\b")


def main():
    found = 0
    for path in sorted((ROOT / "crates").rglob("*.rs")):
        name = path.relative_to(ROOT).as_posix()
        if name.startswith(ALLOWED):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for match in PATTERN.finditer(line):
                print(f"{name}:{number}: {match.group()} belongs in {ALLOWED[0]}")
                found += 1
    if found:
        return 1
    print("only the CDP driver names DevTools protocol methods")
    return 0


if __name__ == "__main__":
    sys.exit(main())
