#!/usr/bin/env python3
"""Exercise the published runtime image and write machine-readable results."""
import json
import subprocess
import time
import urllib.request

BASE = "http://127.0.0.1:7300"


def request(path, data=None):
    headers = {"Authorization": "Bearer image-test-agent-token-0000000000"}
    if data:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(BASE + path, data=data, headers=headers)
    with urllib.request.urlopen(req, timeout=10) as response:
        return response.status, response.read()


def mcp(method, params, ident):
    body = json.dumps({"jsonrpc": "2.0", "id": ident, "method": method,
                       "params": params}).encode()
    return json.loads(request("/mcp", body)[1])


result = {"security_option": "custom seccomp; apparmor confined"}
started = time.monotonic()
for _ in range(60):
    try:
        result["healthz"] = request("/healthz")[0]
        break
    except Exception:
        time.sleep(1)
result["healthz_s"] = round(time.monotonic() - started, 2)
tools = mcp("tools/list", {}, 1)["result"]["tools"]
result["tools"] = len(tools)
mcp("tools/call", {"name": "execute", "arguments": {
    "code": "doghot.navigate('data:text/html,<input aria-label=campo><a href=%23x>enlace</a>');"}}, 2)
view = mcp("tools/call", {"name": "query", "arguments": {"code": "return doghot.view();"}}, 3)
view_text = view.get("result", {}).get("content", [{}])[0].get("text", "")
result["view_ok"] = view_text.startswith("@view")
result["view_elements"] = len(view_text.splitlines())
# The agent's keyboard reaches the browser's own UI: none of these may work.
def execute(code, ident):
    reply = mcp("tools/call", {"name": "execute", "arguments": {"code": code}}, ident)
    return reply.get("result", {}).get("content", [{}])[0].get("text", "")


hostname = subprocess.check_output(["docker", "exec", "doghot-smoke", "cat", "/etc/hostname"],
                                   text=True).strip()
start = "doghot.navigate('data:text/html,<title>t</title>'); doghot.wait(500);"
file_text = execute(start + """
    doghot.try(() => { doghot.key('ctrl+l'); doghot.type('file:///etc/hostname'); doghot.key('Return'); });
    doghot.wait(1500);
    const read = doghot.try(() => doghot.read()); return read.ok ? read.value : '';""", 20)
result["file_url_blocked"] = hostname not in file_text
title = execute(start + """
    doghot.try(() => { doghot.key('ctrl+shift+j'); doghot.wait(2000);
                       doghot.type("document.title='DEVTOOLS'"); doghot.key('Return'); });
    doghot.wait(1000); const t = doghot.try(() => doghot.title()); return t.ok ? t.value : '';""", 21)
result["devtools_blocked"] = "DEVTOOLS" not in title
title = execute(start + """
    doghot.try(() => { doghot.key('ctrl+l'); doghot.type("javascript:document.title='JSURL'"); doghot.key('Return'); });
    doghot.wait(1000); const t = doghot.try(() => doghot.title()); return t.ok ? t.value : '';""", 22)
result["javascript_url_blocked"] = "JSURL" not in title

ps = subprocess.check_output(["docker", "exec", "doghot-smoke", "ps", "-eo", "uid=,args="], text=True)
result["root_processes"] = sum(line.lstrip().startswith("0 ") for line in ps.splitlines())
result["no_sandbox_flag"] = "--no-sandbox" in ps
result["chromium_alive"] = "chromium" in ps.lower()
result["xvnc_alive"] = "Xvnc" in ps
result["profile_files"] = int(subprocess.check_output(
    ["docker", "exec", "doghot-smoke", "sh", "-c", "find /data/profile -type f | wc -l"], text=True).strip())
time.sleep(30)
result["memory_idle"] = subprocess.check_output(
    ["docker", "stats", "--no-stream", "--format", "{{.MemUsage}}", "doghot-smoke"], text=True).strip()
mcp("tools/call", {"name": "query", "arguments": {"code": "return doghot.view({ mode: 'compact' });"}}, 4)
result["memory_after_navigation"] = subprocess.check_output(
    ["docker", "stats", "--no-stream", "--format", "{{.MemUsage}}", "doghot-smoke"], text=True).strip()
result["image_size_bytes"] = int(subprocess.check_output(
    ["docker", "image", "inspect", "doghot:test", "--format", "{{.Size}}"], text=True).strip())
result["shortcut_blocked"] = "blocked" in execute("doghot.key('ctrl+l');", 30)
result["toolbar_click_blocked"] = "outside the web page" in execute("doghot.click('640,40');", 31)
result["last_tab_kept"] = "last tab" in execute("doghot.tabs.close(0);", 32)
# A profile with restored tabs must come back every time.
result["restart_ok"] = True
for attempt in range(3):
    subprocess.check_call(["docker", "restart", "doghot-smoke"], stdout=subprocess.DEVNULL)
    for _ in range(60):
        try:
            request("/healthz")
            break
        except Exception:
            time.sleep(1)
    else:
        result["restart_ok"] = False
        break
print(json.dumps(result, indent=2), flush=True)
assert result["healthz"] == 200 and result["healthz_s"] < 60
assert result["tools"] == 3 and result["view_ok"]
assert result["root_processes"] == 0 and not result["no_sandbox_flag"]
assert result["restart_ok"]
assert result["file_url_blocked"] and result["devtools_blocked"]
assert result["javascript_url_blocked"]
assert result["shortcut_blocked"] and result["toolbar_click_blocked"] and result["last_tab_kept"]
