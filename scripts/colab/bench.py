#!/usr/bin/env python3
"""Build and exercise doghot in a CPU-only Google Colab VM."""

import json
import os
import pathlib
import statistics
import subprocess
import tarfile
import tempfile
import time
import urllib.request


def run(args, **kwargs):
    return subprocess.run(args, check=True, text=True, **kwargs)


def download_source(root):
    url = os.environ.get("DOGHOT_SRC_URL")
    if url:
        request = urllib.request.Request(url)
    else:
        url = "https://api.github.com/repos/Wagustin/doghotbrowser/tarball/main"
        token = os.environ.get("GH_TOKEN")
        if not token:
            raise RuntimeError("Set DOGHOT_SRC_URL or GH_TOKEN.")
        request = urllib.request.Request(
            url,
            headers={
                "Authorization": "Bearer " + token,
                "Accept": "application/vnd.github+json",
                "User-Agent": "doghot-colab-bench",
            },
        )
    with urllib.request.urlopen(request, timeout=120) as response:
        archive = root / "source.tar.gz"
        archive.write_bytes(response.read())
    with tarfile.open(archive, "r:gz") as bundle:
        base = pathlib.Path(bundle.getmembers()[0].name).parts[0]
        for member in bundle.getmembers():
            target = pathlib.PurePosixPath(member.name)
            if target.is_absolute() or ".." in target.parts:
                raise RuntimeError("Unsafe path in source archive.")
        bundle.extractall(root / "source", filter="data")
    return root / "source" / base


def install():
    run(["apt-get", "update", "-qq"])
    run(["apt-get", "install", "-y", "-qq", "xvfb", "tigervnc-standalone-server",
         "curl", "ca-certificates", "gnupg", "python3"])
    deb = "/tmp/google-chrome-stable_current_amd64.deb"
    run(["curl", "-fsSL", "-o", deb,
         "https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb"])
    run(["apt-get", "install", "-y", "-qq", deb])
    run(["sh", "-c", "curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal"])


def tree_pss_mb(root_pid):
    pending, seen, total = [root_pid], set(), 0
    while pending:
        pid = pending.pop()
        if pid in seen:
            continue
        seen.add(pid)
        proc = pathlib.Path("/proc") / str(pid)
        try:
            for child in (proc / "task" / str(pid) / "children").read_text().split():
                pending.append(int(child))
            for line in (proc / "smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
                    break
        except (OSError, ValueError):
            pass
    return round(total / 1024, 2)


def mcp_call(name, arguments):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": {"name": name, "arguments": arguments}}).encode()
    request = urllib.request.Request(
        "http://127.0.0.1:7300/mcp", body,
        {"Content-Type": "application/json", "Authorization": "Bearer colab-bench"},
    )
    started = time.perf_counter()
    with urllib.request.urlopen(request, timeout=30) as response:
        payload = json.load(response)
    return (time.perf_counter() - started) * 1000, payload


def main():
    install()
    os.environ["PATH"] = str(pathlib.Path.home() / ".cargo/bin") + ":" + os.environ["PATH"]
    os.environ["CARGO_TARGET_DIR"] = "/tmp/target"
    with tempfile.TemporaryDirectory(prefix="doghot-bench-") as temporary:
        root = pathlib.Path(temporary)
        project = download_source(root)
        run(["rustup", "toolchain", "install", "1.88.0", "--profile", "minimal"])
        run(["cargo", "build", "--release", "--locked", "-p", "doghotd"], cwd=project)
        display = ":99"
        config = root / "doghot.toml"
        config.write_text(
            f'profile_dir = "{root}/profile"\nstate_dir = "{root}/state"\n'
            f'chromium = "/usr/bin/google-chrome-stable"\ndisplay = "{display}"\n'
            f'socket = "{root}/rfb.sock"\nhttp_addr = "127.0.0.1:7300"\n'
            'agent_token = "colab-bench"\nhuman_token = "colab-human"\n'
            'width = 1280\nheight = 800\n'
        )
        env = dict(os.environ, DISPLAY=display, DOGHOT_CHROMIUM="/usr/bin/google-chrome-stable")
        binary = os.environ["CARGO_TARGET_DIR"] + "/release/doghot"
        server = subprocess.Popen([binary, "serve", "--config", str(config)], env=env)
        try:
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                try:
                    urllib.request.urlopen("http://127.0.0.1:7300/healthz", timeout=2)
                    break
                except Exception:
                    if server.poll() is not None:
                        raise RuntimeError("doghot serve exited before becoming healthy")
                    time.sleep(1)
            else:
                raise RuntimeError("doghot health check timed out")
            page = root / "test.html"
            page.write_text(
                """<input id="q"><button id="go"
                onclick="document.title=document.querySelector('#q').value">Go</button>"""
            )
            url = page.as_uri()
            action_ms = {}
            for action, args in (
                ("navigate", {"url": url}),
                ("view", {"mode": "lines", "budget": 1200}),
                ("click", {"target": "x,y"}),
                ("type", {"text": "doghot colab benchmark"}),
            ):
                elapsed, _ = mcp_call(action, args)
                action_ms[action] = round(elapsed, 3)
            views = [mcp_call("view", {"mode": "lines", "budget": 1200})[0] for _ in range(20)]
            result = {
                "latency_ms": {
                    "actions": action_ms,
                    "view_median": round(statistics.median(views), 3),
                    "view_p95": round(sorted(views)[18], 3),
                },
                "ram_pss_mb": tree_pss_mb(server.pid),
                "versions": {
                    "doghot": subprocess.check_output([binary, "--version"], text=True).strip(),
                    "chrome": subprocess.check_output(
                        ["google-chrome-stable", "--version"], text=True
                    ).strip(),
                    "rustc": subprocess.check_output(["rustc", "--version"], text=True).strip(),
                },
            }
            output = pathlib.Path("/content/bench-out.json")
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(json.dumps(result, indent=2) + "\n")
            print("RESULT_BEGIN")
            print(json.dumps(result, indent=2))
            print("RESULT_END")
        finally:
            server.terminate()
            server.wait(timeout=10)


if __name__ == "__main__":
    main()
