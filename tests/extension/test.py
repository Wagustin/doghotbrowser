#!/usr/bin/env python3
"""Checks that the extension of DOGHOT_DRIVER=extension installs, talks to doghot
and stays out of the other drivers.

Usage: test.py IMAGE OTHER_IMAGE, where the second is the same code built again,
so its extension has another id."""
import http.server
import json
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
IMAGE, OTHER = (sys.argv[1:3] + [""])[:2]
NAME = "doghot-extension"
VOLUME = "doghot-extension-data"
AGENT = "extension-test-agent-token-0000000"
HUMAN = "extension-test-human-token-0000000"
CONNECTED = "the browser extension connected"
COOKIE = """<!doctype html><title>Cookie</title><p id=c></p><script>
c.textContent='before: ['+document.cookie+']';document.cookie='kept=yes; max-age=86400'</script>"""
FAILED = []


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(COOKIE.encode())

    def log_message(self, *_):
        pass


def docker(*args):
    return subprocess.run(["docker", *args], check=True, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout


def inside(command):
    return docker("exec", NAME, "sh", "-c", command)


def log():
    return docker("logs", NAME)


def check(what, ok, seen=""):
    print(("ok    " if ok else "FAIL  ") + what + ("" if ok else "\n      " + str(seen)[-3000:]), flush=True)
    if not ok:
        FAILED.append(what)


def script(code):
    """Runs a Code Mode script and returns the text it answered."""
    request = urllib.request.Request(
        "http://127.0.0.1:7300/mcp",
        json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": "execute", "arguments": {"code": code}}}).encode(),
        {"Authorization": f"Bearer {AGENT}", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=70) as reply:
        return json.loads(reply.read())["result"]["content"][0]["text"]


def healthy():
    for _ in range(120):
        try:
            with urllib.request.urlopen("http://127.0.0.1:7300/healthz", timeout=2) as reply:
                if reply.status == 200:
                    return True
        except OSError:
            pass
        time.sleep(0.5)
    return False


def start(driver, image=IMAGE):
    docker("run", "-d", "--name", NAME, "--shm-size=512m", "--cap-drop", "ALL",
           "--security-opt", "no-new-privileges",
           "--security-opt", f"seccomp={ROOT}/docker/seccomp-doghot.json",
           "--add-host", "site:host-gateway", "-p", "127.0.0.1:7300:7300",
           "-v", f"{VOLUME}:/data",
           "-e", f"DOGHOT_TOKEN_AGENT={AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={HUMAN}",
           "-e", f"DOGHOT_DRIVER={driver}", "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site", image)
    check(f"{driver}: the container is healthy", healthy(), log())


def stop():
    docker("stop", "-t", "20", NAME)
    check("Chromium quit when asked", "did not quit when asked" not in log(), log())
    docker("rm", NAME)


def bridges():
    """Process ids of the native messaging hosts."""
    return inside(
        "for p in /proc/[0-9]*; do [ \"$(cat $p/comm 2>/dev/null)\" = doghot ] || continue; "
        "tr '\\0' ' ' < $p/cmdline | grep -q chrome-extension:// && echo ${p#/proc/}; done; true").split()


def tabs():
    return script("return doghot.tabs.list();")


def the_link():
    seen = tabs()
    check("tabs.list() answers through the extension", "about:blank" in seen, seen)
    check("one native host runs", len(bridges()) == 1, bridges())

    listening = inside("cat /proc/net/tcp /proc/net/tcp6 | awk '$4==\"0A\"{print $2}'").split()
    check("only the daemon's port listens", {a.split(":")[1] for a in listening} == {"1C84"}, listening)

    chromium = inside(
        "for p in /proc/[0-9]*; do [ \"$(cat $p/comm 2>/dev/null)\" = chromium ] || continue; "
        "tr '\\0' ' ' < $p/cmdline; echo; grep '^NSpid' $p/status; done")
    check("no debugging channel and the sandbox is on",
          "remote-debugging" not in chromium and "no-sandbox" not in chromium, chromium)
    lines = chromium.splitlines()
    renderers = [lines[i + 1].split() for i, line in enumerate(lines[:-1]) if "--type=renderer" in line]
    check("renderers have their own process namespace",
          renderers and all(len(ids) > 2 for ids in renderers), renderers)

    before = log().count(CONNECTED)
    inside(f"kill {bridges()[0]}")
    deadline = time.time() + 10
    while log().count(CONNECTED) == before and time.time() < deadline:
        time.sleep(0.2)
    check("a killed native host comes back", log().count(CONNECTED) > before, log())
    seen = tabs()
    check("and the tabs answer again", "about:blank" in seen, seen)

    stranger = subprocess.Popen(["docker", "exec", "-i", NAME, "doghot", "chrome-extension://x/"],
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        stranger.wait(timeout=10)
        ended = True
    except subprocess.TimeoutExpired:
        stranger.kill()
        ended = False
    check("a native host that Chromium did not start is let go", ended, log())
    check("and is reported", "rejected extension link: not started by our Chromium" in log(), log())
    seen = tabs()
    check("without breaking the real link", "about:blank" in seen, seen)


def extension_ids(image):
    listing = docker("run", "--rm", "--entrypoint", "sh", image, "-c",
                     "ls /usr/share/chromium/extensions")
    return [name.removesuffix(".json") for name in listing.split()]


def installed():
    """The extensions the profile still has, by id."""
    found = set()
    for name in ("Preferences", "Secure Preferences"):
        text = docker("run", "--rm", "-v", f"{VOLUME}:/data", "--entrypoint", "sh", IMAGE, "-c",
                      f"cat '/data/profile/Default/{name}' 2>/dev/null || echo '{{}}'")
        settings = json.loads(text).get("extensions", {}).get("settings", {})
        found |= {ident for ident, value in settings.items() if value.get("path")}
    return found


def main():
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    [ours], [other] = extension_ids(IMAGE), extension_ids(OTHER)
    check("each build has its own extension id", ours != other, ours)

    start("extension")
    check("the extension connects", CONNECTED in log(), log())
    the_link()
    stop()

    for driver in ("cdp", "computer"):
        start(driver)
        time.sleep(5)
        check(f"{driver}: no native host and no link",
              not bridges() and CONNECTED not in log(), log())
        stop()

    # The same profile going back and forth keeps the session.
    start("cdp")
    script("return doghot.navigate('http://site:8000/cookie');")
    stop()
    start("extension")
    seen = tabs()
    check("extension: the tabs of the cdp run are restored", "site:8000/cookie" in seen, seen + log())
    stop()
    start("cdp")
    script("return doghot.navigate('http://site:8000/cookie');")
    seen = script("return doghot.read();")
    check("cdp: the cookie survived", "before: [kept=yes]" in seen, seen)
    stop()
    start("extension")
    check("extension: connects again", CONNECTED in log(), log())
    stop()

    # An image built again has a new extension, and the old one must go.
    start("extension", OTHER)
    check("another build: its extension connects", CONNECTED in log(), log())
    time.sleep(5)
    stop()
    left = installed()
    check("another build: only the new extension stays", other in left and ours not in left, left)


if __name__ == "__main__":
    docker("volume", "create", VOLUME)
    try:
        main()
    finally:
        print(subprocess.run(["docker", "logs", NAME], text=True, capture_output=True).stderr[-4000:]
              if FAILED else "")
        subprocess.run(["docker", "rm", "-f", NAME], capture_output=True)
        subprocess.run(["docker", "volume", "rm", VOLUME], capture_output=True)
    sys.exit(f"failed: {FAILED}" if FAILED else 0)
