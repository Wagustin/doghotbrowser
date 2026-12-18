import json
import os
import pathlib
import re
import subprocess
import time
import urllib.request

root = pathlib.Path(__file__).resolve().parents[1]
profile = pathlib.Path("/tmp/doghot-e2e-profile")
state = pathlib.Path("/tmp/doghot-e2e-state")
config = pathlib.Path("/tmp/doghot-e2e.toml")
config.write_text(
    f'profile = "{profile}"\nstate_dir = "{state}"\n'
    f'chromium = "{os.environ.get("CHROME_BIN", "google-chrome-stable")}"\n'
    'display = ":99"\nsocket = "/tmp/doghot-e2e.sock"\n'
    'listen = "127.0.0.1:7300"\n'
)
env = dict(os.environ, DOGHOT_AGENT_TOKEN="wave8-agent",
           DOGHOT_HUMAN_TOKEN="wave8-human")
log = open("doghot.log", "w")
server = subprocess.Popen(
    ["target/debug/doghot", "serve", "--config", str(config)],
    env=env, stdout=log, stderr=subprocess.STDOUT,
)
result = {"checks": {}, "pss_kb": {}, "service_log": "doghot.log"}

def call(name, arguments=None, request_id=1):
    request = urllib.request.Request(
        "http://127.0.0.1:7300/mcp",
        data=json.dumps({"jsonrpc":"2.0","id":request_id,"method":"tools/call",
                         "params":{"name":name,"arguments":arguments or {}}}).encode(),
        headers={"Authorization":"Bearer wave8-agent",
                 "Content-Type":"application/json"})
    with urllib.request.urlopen(request) as response:
        return json.loads(response.read())

def tool_text(response):
    return response.get("result", {}).get("content", [{}])[0].get("text", "")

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

try:
    deadline = time.time() + 45
    while time.time() < deadline:
        try:
            with urllib.request.urlopen("http://127.0.0.1:7300/healthz") as r:
                result["checks"]["healthz"] = r.status == 200
                break
        except Exception:
            time.sleep(.5)
    if not result["checks"].get("healthz"):
        log.flush()
        raise RuntimeError(f"doghot /healthz did not become ready: {pathlib.Path('doghot.log').read_text()}")
    result["navigate_response"] = call("navigate", {
        "url": (root / "tests/e2e/page.html").as_uri()})
    result["checks"]["mcp_navigate"] = "error" not in result["navigate_response"]
    time.sleep(1)
    view = tool_text(call("view", request_id=2))
    result["checks"]["view"] = bool(view)
    field = re.search(r'#(\d+)\s+textbox\s+"Mensaje"', view)
    if not field:
        field = re.search(r'#(\d+)\s+textbox', view)
    if field:
        result["click_response"] = call("click", {"target": f'#{field.group(1)}'}, 3)
        result["checks"]["click"] = "error" not in result["click_response"]
        typed = call("type", {"text": "hola ñandú", "wpm": 300}, 4)
        result["checks"]["type"] = "error" not in typed
        time.sleep(.5)
        after = tool_text(call("view", request_id=5))
        result["checks"]["typed_text_visible"] = "hola ñandú" in after
        result["page_text"] = after
        result["checks"]["trusted_mouse_order"] = (
            '"mousemove"' in after and '"mousedown"' in after
            and '"trusted":true' in after
            and after.find('"mousemove"') < after.find('"mousedown"'))
    else:
        result["checks"]["click"] = result["checks"]["type"] = False
        result["checks"]["typed_text_visible"] = False
        result["checks"]["trusted_mouse_order"] = False
        result["view_error"] = view
    chrome_pids = subprocess.run(["pgrep", "-f", "chrome|chromium"],
                                 capture_output=True, text=True).stdout.split()
    root_chrome = next((int(pid) for pid in chrome_pids
                        if pathlib.Path(f"/proc/{pid}").exists()
                        and "--user-data-dir=" in pathlib.Path(
                            f"/proc/{pid}/cmdline").read_bytes().decode(errors="ignore")), None)
    if root_chrome:
        os.kill(root_chrome, 9)
        deadline = time.time() + 25
        replacement = None
        while time.time() < deadline:
            candidates = subprocess.run(["pgrep", "-f", "chrome|chromium"],
                                        capture_output=True, text=True).stdout.split()
            replacement = next((int(pid) for pid in candidates
                               if int(pid) != root_chrome and pathlib.Path(f"/proc/{pid}").exists()), None)
            if replacement:
                break
            time.sleep(.5)
        result["checks"]["chromium_recovered"] = replacement is not None
    else:
        result["checks"]["chromium_recovered"] = False
    time.sleep(2)
    try:
        roots = [server.pid] + [int(pid) for pid in subprocess.run(
            ["pgrep", "-f", "Xvnc"], capture_output=True, text=True).stdout.split()]
        pids = set()
        for pid in roots:
            pids |= descendants(pid)
        for pid in pids:
            try:
                for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                    if line.startswith("Pss:"):
                        result["pss_kb"][str(pid)] = int(line.split()[1])
                        break
            except (OSError, ValueError):
                pass
        result["checks"]["pss_measured"] = bool(result["pss_kb"])
    except (OSError, subprocess.SubprocessError):
        result["checks"]["pss_measured"] = False
finally:
    server.terminate()
    server.wait(timeout=10)
    log.close()
pathlib.Path("bench-out.json").write_text(json.dumps(result, indent=2) + "\n")
