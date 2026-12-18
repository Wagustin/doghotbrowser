import json
import os
import pathlib
import subprocess
import time
import urllib.request

root = pathlib.Path(__file__).resolve().parents[1]
profile = pathlib.Path("/tmp/doghot-e2e-profile")
config = pathlib.Path("/tmp/doghot-e2e.toml")
config.write_text(
    f'profile = "{profile}"\nchromium = "/usr/bin/chromium"\n'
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
try:
    deadline = time.time() + 45
    while time.time() < deadline:
        try:
            with urllib.request.urlopen("http://127.0.0.1:7300/healthz") as r:
                result["checks"]["healthz"] = r.status == 200
                break
        except Exception:
            time.sleep(.5)
    request = urllib.request.Request(
        "http://127.0.0.1:7300/mcp",
        data=json.dumps({"jsonrpc":"2.0","id":1,"method":"tools/call",
                         "params":{"name":"navigate","arguments":{
                             "url":(root / "tests/e2e/page.html").as_uri()}}}).encode(),
        headers={"Authorization":"Bearer wave8-agent",
                 "Content-Type":"application/json"})
    with urllib.request.urlopen(request) as r:
        result["navigate_response"] = json.loads(r.read())
    result["checks"]["mcp_navigate"] = "error" not in result["navigate_response"]
    result["findings"] = "See tests/e2e/HALLAZGOS.md; further browser interaction checks depend on view/actionability."
finally:
    children = subprocess.check_output(
        ["pgrep", "-f", "chromium"], text=True).split() if server.poll() is None else []
    for pid in children:
        try:
            for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    result["pss_kb"][pid] = int(line.split()[1])
                    break
        except (OSError, ValueError):
            pass
    server.terminate()
    server.wait(timeout=10)
    log.close()
pathlib.Path("bench-out.json").write_text(json.dumps(result, indent=2) + "\n")
