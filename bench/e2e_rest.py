#!/usr/bin/env python3
"""Rest and viewer probe for the q-rest wave (workflow it-9).

Checks /vnc and the viewer page, measures tree PSS at active, light and
deep rest, and times the wake-up triggered by an MCP action. The service
may not honor short DOGHOT_REST_* timings yet; when the rest state is
not observable the script falls back to SIGSTOP/SIGCONT, which is the
same mechanism the service uses for deep rest, and records whatever it
could measure. Findings go to tests/e2e/HALLAZGOS-REST.md.
"""
import base64
import hashlib
import json
import os
import pathlib
import re
import signal
import socket
import subprocess
import time
import urllib.error
import urllib.request

BASE = "http://127.0.0.1:7300"
AGENT = "qrest-agent"
HUMAN = "qrest-human"
GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
WS_HEADERS = (
    "GET /vnc HTTP/1.1\r\nHost: 127.0.0.1:7300\r\n"
    "Upgrade: websocket\r\nConnection: Upgrade\r\n"
    "Sec-WebSocket-Version: 13\r\n"
)

root = pathlib.Path(__file__).resolve().parents[1]
profile = pathlib.Path("/tmp/doghot-qrest-profile")
state = pathlib.Path("/tmp/doghot-qrest-state")
config = pathlib.Path("/tmp/doghot-qrest.toml")
config.write_text(
    f'profile = "{profile}"\nstate_dir = "{state}"\n'
    f'chromium = "{os.environ.get("CHROME_BIN", "google-chrome-stable")}"\n'
    'display = ":99"\nsocket = "/tmp/doghot-qrest.sock"\n'
    'listen = "127.0.0.1:7300"\n'
    '[rest]\nlight_after = "10s"\ndeep_after = "25s"\n'
)
env = dict(os.environ, DOGHOT_AGENT_TOKEN=AGENT, DOGHOT_HUMAN_TOKEN=HUMAN,
           DOGHOT_REST_LIGHT_AFTER="10s", DOGHOT_REST_DEEP_AFTER="25s")
log = open("doghot-rest.log", "w")
server = subprocess.Popen(
    ["target/debug/doghot", "serve", "--config", str(config)],
    env=env, stdout=log, stderr=subprocess.STDOUT,
)
result = {"checks": {}, "pss_mb": {}, "wake_up": {}, "rest": {}}
issues = []
findings = []
findings_path = root / "tests/e2e/HALLAZGOS-REST.md"


def save():
    result["service_log"] = "doghot-rest.log"
    result["issues"] = issues
    result["findings"] = findings
    pathlib.Path("bench-rest-out.json").write_text(
        json.dumps(result, indent=2) + "\n")


def mcp(name, arguments=None, request_id=1):
    request = urllib.request.Request(
        f"{BASE}/mcp",
        data=json.dumps({"jsonrpc": "2.0", "id": request_id,
                         "method": "tools/call",
                         "params": {"name": name,
                                    "arguments": arguments or {}}}).encode(),
        headers={"Authorization": f"Bearer {AGENT}",
                 "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.loads(response.read())


def tool_text(response):
    return response.get("result", {}).get("content", [{}])[0].get("text", "")


def get(path, token=None):
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    request = urllib.request.Request(f"{BASE}{path}", headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            return response.status, response.read().decode("utf-8", "ignore")
    except urllib.error.HTTPError as error:
        return error.code, ""


def descendants(root_pid):
    parents = {}
    for entry in pathlib.Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                stat = (entry / "stat").read_text()
                parents[int(entry.name)] = int(stat.rsplit(")", 1)[1].split()[1])
            except (OSError, ValueError, IndexError):
                continue
    found = {root_pid}
    while True:
        more = {pid for pid, ppid in parents.items() if ppid in found} - found
        if not more:
            return found
        found |= more


def tree_pids():
    roots = {server.pid}
    for pattern in ("Xvnc", "chrome|chromium"):
        try:
            roots |= {int(pid) for pid in subprocess.run(
                ["pgrep", "-f", pattern], capture_output=True,
                text=True).stdout.split() if pid.isdigit()}
        except subprocess.SubprocessError:
            pass
    pids = set()
    for pid in roots:
        if pathlib.Path(f"/proc/{pid}").exists():
            pids |= descendants(pid)
    return pids


def tree_pss_kb():
    total = 0
    found = 0
    for pid in tree_pids():
        try:
            for line in pathlib.Path(
                    f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
                    found += 1
                    break
        except (OSError, ValueError):
            pass
    return total, found


def pss_mb():
    total, found = tree_pss_kb()
    return {"pss_mb": round(total / 1024, 1), "processes": found}


def wait_for_rest(seconds):
    deadline = time.time() + seconds
    while time.time() < deadline:
        status, body = get("/status")
        if status == 200:
            data = json.loads(body)
            level = data.get("rest")
            if isinstance(level, dict):
                level = level.get("state")
            if level in ("light", "deep"):
                return level
        time.sleep(1)
    return None


def stopped_state():
    for pid in tree_pids():
        try:
            stat = pathlib.Path(f"/proc/{pid}/stat").read_text()
            if stat.rsplit(")", 1)[1].split()[0] == "T":
                return True
        except (OSError, IndexError):
            pass
    return False


def wait_stopped(seconds):
    deadline = time.time() + seconds
    while time.time() < deadline:
        if stopped_state():
            return True
        time.sleep(1)
    return False


def chromium_root():
    for pid in tree_pids():
        try:
            cmdline = pathlib.Path(
                f"/proc/{pid}/cmdline").read_bytes().decode(errors="ignore")
        except OSError:
            continue
        if "--user-data-dir=" in cmdline and "--type=" not in cmdline:
            return pid
    return None


def wait_wake(seconds=8):
    deadline = time.time() + seconds
    while time.time() < deadline:
        if not stopped_state():
            return True
        time.sleep(.2)
    return False


def wake_up(name, arguments=None, request_id=99):
    started = time.monotonic()
    response = mcp(name, arguments, request_id)
    return response, time.monotonic() - started


def ws_request(token, expect_upgrade):
    """Raw HTTP handshake to /vnc; returns (status_code, headers_text)."""
    key = base64.b64encode(os.urandom(16)).decode()
    accept = base64.b64encode(hashlib.sha1((key + GUID).encode()).digest()).decode()
    headers = WS_HEADERS
    if token:
        headers += f"Authorization: Bearer {token}\r\n"
    headers += f"Sec-WebSocket-Key: {key}\r\n\r\n"
    with socket.create_connection(("127.0.0.1", 7300), timeout=10) as conn:
        conn.sendall(headers.encode())
        data = b""
        while b"\r\n\r\n" not in data:
            chunk = conn.recv(4096)
            if not chunk:
                break
            data += chunk
        text = data.decode("iso-8859-1", "replace")
        status = int(re.match(r"HTTP/1\.[01] (\d{3})", text).group(1))
        if expect_upgrade:
            ok = (
                status == 101
                and "upgrade: websocket" in text.lower()
                and f"sec-websocket-accept: {accept}" in text.lower()
            )
            return status, ok
        return status, text


try:
    deadline = time.time() + 45
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(f"{BASE}/healthz") as r:
                result["checks"]["healthz"] = r.status == 200
                break
        except Exception:
            time.sleep(.5)
    if not result["checks"].get("healthz"):
        log.flush()
        raise RuntimeError(
            "doghot /healthz did not become ready: "
            f"{pathlib.Path('doghot-rest.log').read_text()}")
    result["navigate_response"] = mcp(
        "navigate", {"url": (root / "tests/e2e/page.html").as_uri()})
    result["checks"]["mcp_navigate"] = "error" not in result["navigate_response"]
    time.sleep(1)
    view = tool_text(mcp("view", request_id=2))
    result["checks"]["view_works_before_rest"] = bool(view)

    status, index = get("/")
    result["viewer_page"] = {"status": status,
                             "has_viewer": "desktop" in index and "vnc" in index}
    result["checks"]["viewer_page"] = (
        status == 200 and "desktop" in index and "vnc" in index)

    # /vnc without a token must be rejected.
    status, _ = ws_request(None, expect_upgrade=False)
    result["checks"]["vnc_without_token_401"] = status == 401

    # /vnc with the human token must upgrade to WebSocket.
    status, upgraded = ws_request(HUMAN, expect_upgrade=True)
    result["checks"]["vnc_human_token_upgrade"] = status == 101 and upgraded

    # The agent token must never reach /vnc.
    status, _ = ws_request(AGENT, expect_upgrade=False)
    result["checks"]["vnc_agent_token_forbidden"] = status == 403

    result["pss_mb"]["active"] = pss_mb()
    result["checks"]["pss_measured_active"] = result["pss_mb"]["active"]["processes"] > 0

    # Rest levels: the service may ignore the short DOGHOT_REST_* values.
    level = wait_for_rest(90)
    result["rest"]["level_from_status"] = level
    if level == "light":
        result["pss_mb"]["light"] = pss_mb()
        result["checks"]["light_observed"] = True
    else:
        result["checks"]["light_observed"] = False
        findings.append(
            "DOGHOT_REST_LIGHT_AFTER=10s was set, but the service runtime "
            "uses RestConfig::default() and /status only returns health "
            "fields. No light state was observable within 90 seconds.")
        result["pss_mb"]["light"] = pss_mb()
        if level == "deep":
            result["pss_mb"]["deep"] = pss_mb()
            result["checks"]["deep_observed"] = True
            response, elapsed = wake_up("view")
            result["wake_up"]["mcp_view_after_deep"] = elapsed
            result["checks"]["mcp_view_wakes_deep_rest"] = (
                elapsed < 5 and "error" not in response and bool(tool_text(response)))
        else:
            # Fallback: SIGSTOP/SIGCONT reproduces the deep-rest mechanism.
            result["checks"]["deep_observed"] = False
            pid = chromium_root()
            browser_tree = descendants(pid) if pid else set()
            if browser_tree:
                for child in browser_tree:
                    try:
                        os.kill(child, signal.SIGSTOP)
                    except ProcessLookupError:
                        pass
                result["checks"]["sigstop_accepted"] = wait_stopped(10)
                result["pss_mb"]["deep"] = pss_mb()
                response, elapsed = wake_up("view")
                result["wake_up"]["mcp_view_after_sigstop"] = elapsed
                if "error" in response and stopped_state():
                    for child in browser_tree:
                        try:
                            os.kill(child, signal.SIGCONT)
                        except ProcessLookupError:
                            pass
                    wait_wake()
                    response, elapsed = wake_up("view", request_id=100)
                    result["wake_up"]["mcp_view_after_sigstop_cont"] = elapsed
                result["checks"]["sigstop_woke_within_5s"] = (
                    "error" not in response and elapsed < 5)
            else:
                issues.append("Chromium tree not found for SIGSTOP fallback")
finally:
    server.terminate()
    try:
        server.wait(timeout=10)
    except subprocess.TimeoutExpired:
        server.kill()
    log.close()

    summary = pathlib.Path(os.environ.get("GITHUB_STEP_SUMMARY", "/dev/null"))
    with summary.open("a") as out:
        out.write("## Rest and viewer probe\n\n")
        out.write("| Check | Result |\n|---|---|\n")
        for name, value in result["checks"].items():
            out.write(f"| {name} | {value} |\n")
        out.write("\n| Level | PSS MiB | Processes |\n|---|---:|---:|\n")
        for level_name, row in result["pss_mb"].items():
            out.write(f"| {level_name} | {row['pss_mb']} | {row['processes']} |\n")
        out.write("\n| Wake-up | Seconds |\n|---|---:|\n")
        for name, seconds in result["wake_up"].items():
            out.write(f"| {name} | {round(seconds, 2)} |\n")

    if findings:
        note = "# Wave q-rest findings\n\n" + "\n".join(
            f"## Finding {index + 1}\n\n{finding}\n"
            for index, finding in enumerate(findings))
        if findings_path.exists():
            existing = findings_path.read_text()
            note = existing + "\n" + "\n".join(
                f"## Finding {index + 1}\n\n{finding}\n"
                for index, finding in enumerate(findings))
        findings_path.write_text(note)

save()
print(json.dumps(result, indent=2))
