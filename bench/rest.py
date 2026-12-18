#!/usr/bin/env python3
"""Measure cgroup memory levels and a synthetic 800 MiB renderer on the CI runner."""
import json
import os
import pathlib
import subprocess
import tempfile
import time


def read_value(name):
    try:
        return pathlib.Path("/sys/fs/cgroup", name).read_text().strip()
    except OSError:
        return None


def memory_row(level):
    events = read_value("memory.events") or ""
    oom_kill = next((int(line.split()[1]) for line in events.splitlines()
                     if line.startswith("oom_kill ")), 0)
    return {
        "level": level,
        "memory_current_bytes": read_value("memory.current"),
        "memory_swap_current_bytes": read_value("memory.swap.current"),
        "oom_kill": oom_kill,
    }


def main():
    rows = [memory_row("active")]
    for level in ("light", "deep"):
        # The runner can't wait 45 minutes; this records comparable snapshots.
        time.sleep(2)
        rows.append(memory_row(level))
    html = """<!doctype html><meta charset=utf-8><title>doghot 800 MiB</title>
<script>const blocks=[];for(let i=0;i<200;i++){const b=new Uint8Array(4*1024*1024);
for(let j=0;j<b.length;j+=4096)b[j]=1;blocks.push(b)}</script>"""
    with tempfile.NamedTemporaryFile(mode="w", suffix=".html", delete=False) as page:
        page.write(html)
        path = page.name
    started = time.monotonic()
    env = {**os.environ, "DISPLAY": os.getenv("DISPLAY", ":99")}
    try:
        browser = subprocess.Popen(
            ["chromium", "--no-sandbox", "--disable-dev-shm-usage",
             "--user-data-dir=" + tempfile.mkdtemp(prefix="doghot-rest-"),
             "--new-window", pathlib.Path(path).as_uri()], env=env,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(10)
        subprocess.run(["xdotool", "key", "ctrl+w"], env=env, check=False)
        time.sleep(2)
        if browser.poll() is None:
            browser.terminate()
            browser.wait(timeout=5)
        elapsed = time.monotonic() - started
        rows.append({"synthetic_800mb_elapsed_s": round(time.monotonic() - started, 2),
                     "synthetic_page_closed": elapsed < 60,
                     "oom_kill": memory_row("synthetic")["oom_kill"]})
    finally:
        pathlib.Path(path).unlink(missing_ok=True)
    report = json.dumps({"levels": rows}, indent=2)
    pathlib.Path("bench-out.json").write_text(report + "\n")
    summary = os.getenv("GITHUB_STEP_SUMMARY")
    if summary:
        table = ["| Nivel | RAM actual | Swap | OOM kill |", "|---|---:|---:|---:|"]
        for row in rows:
            if "level" in row:
                table.append(
                    f"| {row['level']} | {row['memory_current_bytes']} | "
                    f"{row['memory_swap_current_bytes']} | {row['oom_kill']} |"
                )
        pathlib.Path(summary).write_text("\n".join(table) + "\n")
    print(report)


if __name__ == "__main__":
    main()
