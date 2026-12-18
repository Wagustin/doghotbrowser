"""Measure the Chromium process tree PSS with and without a virtual display."""
import json
import os
import subprocess
import time

CHROME = os.environ.get("CHROME_BIN", "/usr/bin/chromium")


def pss_mb(pid):
    total = 0
    pending = [pid]
    while pending:
        current = pending.pop()
        children = subprocess.run(
            ["pgrep", "-P", str(current)], capture_output=True, text=True
        ).stdout.split()
        pending.extend(map(int, children))
        try:
            with open(f"/proc/{current}/smaps_rollup") as info:
                total += sum(
                    int(line.split()[1])
                    for line in info
                    if line.startswith("Pss:")
                )
        except FileNotFoundError:
            pass
    return round(total / 1024, 1)


def measure(headless):
    profile = f"/tmp/doghot-probe-{int(headless)}"
    command = [
        CHROME, f"--user-data-dir={profile}", "--no-sandbox",
        "--disable-gpu", "--no-first-run", "--window-size=1280,800",
        "--remote-debugging-port=0", "about:blank",
    ]
    if headless:
        command.insert(1, "--headless=new")
    process = subprocess.Popen(
        command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )
    try:
        time.sleep(5)
        return pss_mb(process.pid)
    finally:
        process.terminate()
        process.wait(timeout=10)


display_server = subprocess.Popen(
    ["Xvnc", ":1", "-geometry", "1280x800", "-depth", "24",
     "-SecurityTypes", "None", "-rfbport", "5901", "-localhost", "yes"],
    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
)
time.sleep(2)
try:
    results = {"headless": {"blank_pss_mb": measure(True)}}
    os.environ["DISPLAY"] = ":1"
    results["headful"] = {"blank_pss_mb": measure(False)}
    with open("bench-out.json", "w", encoding="utf-8") as output:
        json.dump(results, output, indent=2)
        output.write("\n")
finally:
    display_server.terminate()
    display_server.wait(timeout=10)
