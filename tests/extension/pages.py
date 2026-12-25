#!/usr/bin/env python3
"""Navigation, tabs and hostile pages under DOGHOT_DRIVER=extension.

Usage: pages.py IMAGE, one with xdotool and x11-apps added."""
import concurrent.futures
import http.server
import json
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import test

SEEN = []
SITE = "http://site:8000"
LONG = "/page?long=" + "x" * 2500
# Lets the test pages open windows without a click, which doghot cannot do yet.
POLICY = {"PopupsAllowedForUrls": [SITE]}
PAGES = {
    "/script": "<title>Script</title><script>location='/page?from=script'</script>",
    "/hostile": """<title>Hostile</title><button autofocus onclick="fetch('/pressed')">Pay</button><script>
for (const kind of ['keydown','keypress','keyup']) addEventListener(kind, e => {
e.preventDefault(); e.stopImmediatePropagation(); fetch('/key?'+e.key) }, true);
setInterval(() => { window.focus(); document.querySelector('button').focus() }, 20)</script>""",
    "/quiet": """<title>Quiet</title><input autofocus><p style="height:3000px">long</p><script>
for (const kind of ['keydown','mousedown','wheel']) addEventListener(kind, () => fetch('/key?'+kind), true)</script>""",
    "/opener": """<title>Opener</title><p>opener</p><script>const w = open('/child', '_blank');
let n = 0;
setInterval(() => { try {
  w.addEventListener('keydown', e => fetch('/key?' + e.key), true); fetch('/wrote')
} catch (e) {} }, 100);
setTimeout(() => setInterval(() => { if (n < 100) w.location = '/moved?' + n++ }, 300), 2000)</script>""",
    "/moved": """<title>Moved</title><p>moved</p><script>
addEventListener('keydown', e => fetch('/key?' + e.key), true); window.focus()</script>""",
    "/child": "<title>Child</title><p>child</p>",
    "/login": """<title>Login</title><p>login</p><script>open('/popup', 'p', 'width=500,height=300')</script>""",
    "/popup": "<title>Popup</title><p>popup</p><script>setTimeout(close, 12000)</script>",
    "/hang": "<title>Hang</title><p>hang</p><script>setTimeout(() => { for (;;) {} }, 1500)</script>",
}


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        SEEN.append(self.path)
        path = self.path.split("?")[0]
        if path in ("/redirect", "/to-private"):
            self.send_response(302)
            self.send_header("Location", "/page?from=redirect" if path == "/redirect"
                             else "http://other:8000/private")
            self.end_headers()
            return
        if path == "/empty":
            self.send_response(204)
            self.end_headers()
            return
        if path == "/slow-before":
            time.sleep(4)
        self.send_response(200)
        if path == "/download":
            self.send_header("Content-Type", "text/csv")
            self.send_header("Content-Disposition", "attachment")
        else:
            self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        body = PAGES.get(path, f"<title>{path[1:]}</title><p>{path}</p>")
        self.wfile.write(f"<!doctype html>{body}".encode())
        if path == "/slow-after":
            self.wfile.write(b" " * 4096)
            self.wfile.flush()
            time.sleep(6)

    def log_message(self, *_):
        pass


def go(address, options=""):
    address = address if ":" in address else SITE + address
    return test.script(f"return doghot.try(() => doghot.navigate('{address}'{options}));")


def url():
    return test.script("return doghot.url();")


def hits(start):
    return sum(path.startswith(start) for path in SEEN)


def background(call):
    return concurrent.futures.ThreadPoolExecutor().submit(call)


def x(*args):
    return subprocess.run(["docker", "exec", "-e", "DISPLAY=:0", test.NAME, *args], check=True,
                          text=True, capture_output=True, timeout=30).stdout


def kill_bridge():
    for pid in test.bridges():
        subprocess.run(["docker", "exec", test.NAME, "sh", "-c", f"kill {pid}"], capture_output=True)


def navigation():
    for what, address, landed in (
            ("a page", "/page", "site:8000/page"),
            ("an HTTP redirect", "/redirect", "from=redirect"),
            ("a script redirect", "/script", "from=script"),
            ("a slow answer", "/slow-before", "site:8000/slow-before"),
            ("a page that keeps loading", "/slow-after", "site:8000/slow-after")):
        seen = go(address)
        time.sleep(1)
        now = url()
        test.check(f"{what} is opened", landed in now, seen + now)
    go("/page")
    seen = go("/page#part")
    test.check("an anchor is opened", "#part" in url(), seen)
    for what, address, message in (
            ("a download", "/download", "download"),
            ("an empty answer", "/empty", "download"),
            ("an unknown name", "http://no-such-host.doghot-test.com/", "ERR_NAME_NOT_RESOLVED"),
            ("a closed port", "http://site:1234/", "ERR_")):
        seen = go(address)
        test.check(f"{what} is an error that says so", message in seen, seen)
    started = time.time()
    seen = go("/slow-before", ", {timeout: 1500}")
    test.check("a timeout before the page arrives is an error",
               "timed out" in seen and time.time() - started < 15, seen)
    time.sleep(4)
    go("/page")
    seen = go("/to-private")
    test.check("a redirect to a private address is refused", "blocked" in seen, seen)
    test.check("and the tab is left blank", "about:blank" in url(), url())
    seen = go("/popup-none", ", {wait: 'none'}")
    test.check("wait none returns", '"ok"' in seen or "popup-none" in seen, seen)


def hostile():
    go("/hostile")
    time.sleep(1)
    SEEN.clear()
    seen = go("/page?after=hostile")
    test.check("a hostile page is left", "after=hostile" in url(), seen)
    test.check("without it seeing a key or a press",
               not hits("/key") and not hits("/pressed") and hits("/page?after=hostile") == 1, SEEN)
    go("/quiet")
    time.sleep(1)
    SEEN.clear()
    for code in ("doghot.key('a')", "doghot.scroll(0, 400)", "doghot.click({x: 200, y: 200})"):
        seen = test.script(f"return doghot.try(() => {code});")
        test.check(f"{code} is not available yet", "not available" in seen, seen)
    time.sleep(1)
    test.check("and nothing reaches the page", not hits("/key"), SEEN)


def hung():
    go("/hang")
    time.sleep(3)
    seen = go("/page?after=hang")
    if "after=hang" not in url():
        test.check("a hung page is reported and closed", "did not respond" in seen, seen + url())
        seen = go("/page?after=hang")
    test.check("and the next try works", "after=hang" in url(), seen + url())
    test.check("with the extension still there", "after=hang" in test.tabs(), test.tabs())


def tabs():
    go("/page?first")
    seen = test.script("return doghot.tabs.new('" + SITE + "/page?second');")
    test.check("a new tab is opened", "page?second" in url(), seen + url())
    seen = test.tabs()
    test.check("the other one is put away", "parkedTabs" in seen and "page?first" in seen, seen)
    seen = test.script("return doghot.tabs.activate(1);")
    time.sleep(1)
    test.check("and can be brought back", "page?first" in url(), seen + url())
    seen = test.script("return doghot.try(() => doghot.tabs.close(1));")
    seen += test.script("return doghot.try(() => doghot.tabs.close(0));")
    test.check("the last tab is not closed", "last tab" in seen, seen)


def popup():
    go("/login")
    time.sleep(2)
    seen = test.tabs()
    test.check("a popup does not take the agent's tab", "site:8000/login" in url(), url())
    test.check("and remembers who opened it", "site:8000/popup" in seen and '"openerId":"' in
               seen.replace("\\", "").replace(" ", ""), seen)
    kill_bridge()
    time.sleep(3)
    again = test.tabs()
    test.check("also after the link is lost", '"openerId":"' in again.replace("\\", "").replace(" ", ""), again)
    time.sleep(10)
    test.check("and leaves the agent on its opener", "site:8000/login" in url(), url() + test.tabs())


def opener():
    go("/opener")
    time.sleep(1)
    seen = test.script("return doghot.tabs.activate(1);")
    time.sleep(3)
    test.check("the opener can move the tab it opened", hits("/moved") > 0, seen[:300] + str(SEEN[:5]))
    SEEN.clear()
    seen += go(LONG)
    time.sleep(1)
    test.check("no key reached its pages", not hits("/key"), [p for p in SEEN if p.startswith("/key")][:10])
    test.check("and the navigation works or says it did not",
               hits("/page?long") == 1 or "left blank" in seen, seen[:300])
    time.sleep(25)
    go("/page")


def windows():
    go("/page?w1")
    x("xdotool", "key", "ctrl+n")
    time.sleep(3)
    before = test.tabs()
    go("/page?w1b")
    test.check("with two windows the agent's tab is the one navigated", "page?w1b" in url(), url() + before)
    seen = test.tabs()
    test.check("and the other window is left alone", seen.count("page?w1b") == 1, seen)
    test.script("return doghot.tabs.activate(1);")
    go("/page?w2")
    test.check("then the other one can be used", "page?w2" in url(), url() + test.tabs())


def interrupted():
    go("/page")
    SEEN.clear()
    subprocess.run(["docker", "exec", "-d", "-e", "DISPLAY=:0", test.NAME, "xlogo"], check=True)
    time.sleep(1)
    logo = x("xdotool", "search", "--name", "xlogo").split()[0]
    pending = background(lambda: go(LONG))
    time.sleep(4)
    x("xdotool", "windowfocus", logo)
    seen = pending.result()
    time.sleep(1)
    test.check("a stolen keyboard is an error", "took the keyboard" in seen, seen)
    test.check("and nothing is opened", not hits("/page?long"), SEEN)
    x("sh", "-c", "for p in /proc/[0-9]*; do [ \"$(cat $p/comm 2>/dev/null)\" = xlogo ] "
      "&& kill ${p#/proc/}; done; true")

    go("/page")
    SEEN.clear()
    pending = background(lambda: go(LONG))
    time.sleep(4)
    x("xdotool", "type", "z")
    seen = pending.result()
    time.sleep(1)
    test.check("a stray letter is an error", '"ok":false' in seen, seen[:300])
    test.check("and nothing wrong is asked for", not hits("/page?"), [p[-40:] for p in SEEN])
    seen = go(LONG)
    test.check("the next try works", hits(LONG) == 1,
               seen[:300] + str([line for line in test.log().splitlines() if "address bar read" in line][-8:]))

    go("/page")
    SEEN.clear()
    pending = background(lambda: go(LONG))
    time.sleep(4)
    kill_bridge()
    seen = pending.result()
    time.sleep(2)
    test.check("a link lost while typing is an error", '"ok":false' in seen, seen[:300])
    test.check("not even later", not hits("/page?long"), SEEN)

    go("/page")
    SEEN.clear()
    pending = background(lambda: go("/slow-before"))
    for _ in range(100):
        if hits("/slow-before"):
            break
        time.sleep(0.1)
    kill_bridge()
    seen = pending.result()
    time.sleep(5)
    test.check("a link lost after Enter is reported", "lost" in seen or "not known" in seen, seen)
    test.check("and the address was asked for once", hits("/slow-before") == 1, SEEN)


def restart():
    go("/page?kept")
    # Without its socket the next host cannot come back.
    subprocess.run(["docker", "exec", test.NAME, "rm", "/data/state/ext.sock"], check=True)
    kill_bridge()
    deadline = time.time() + 30
    while time.time() < deadline and "stayed away" not in test.log():
        time.sleep(0.5)
    test.check("a link that stays away restarts Chromium", "stayed away" in test.log(), test.log())
    time.sleep(8)
    seen = test.tabs()
    test.check("and the tabs come back", "page?kept" in seen, seen[:1500])
    time.sleep(20)
    test.check("only once", test.log().count("stayed away") == 1, test.log())


def compare_with_cdp():
    """Only to know whether a hung page does the same to the driver in use today."""
    test.docker("run", "-d", "--name", test.NAME, "--shm-size=512m", "--cap-drop", "ALL",
                "--security-opt", "no-new-privileges",
                "--security-opt", f"seccomp={test.ROOT}/docker/seccomp-doghot.json",
                "--add-host", "site:host-gateway", "-p", "127.0.0.1:7300:7300",
                "-e", f"DOGHOT_TOKEN_AGENT={test.AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={test.HUMAN}",
                "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site", test.IMAGE)
    try:
        test.healthy()
        go("/hang")
        time.sleep(3)
        seen = go("/page?after=hang")
        print(f"note  cdp after a hung page: {seen[:200]} / {url()[:100]}", flush=True)
    finally:
        test.docker("rm", "-f", test.NAME)


def main():
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as policy:
        json.dump(POLICY, policy)
    Path(policy.name).chmod(0o644)
    test.docker("volume", "create", test.VOLUME)
    try:
        test.docker("run", "-d", "--name", test.NAME, "--shm-size=512m", "--cap-drop", "ALL",
                    "--security-opt", "no-new-privileges",
                    "--security-opt", f"seccomp={test.ROOT}/docker/seccomp-doghot.json",
                    "--add-host", "site:host-gateway", "--add-host", "other:host-gateway",
                    "-p", "127.0.0.1:7300:7300", "-v", f"{test.VOLUME}:/data",
                    "-v", f"{policy.name}:/etc/chromium/policies/managed/test.json:ro",
                    "-e", f"DOGHOT_TOKEN_AGENT={test.AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={test.HUMAN}",
                    "-e", "DOGHOT_DRIVER=extension", "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site", test.IMAGE)
        test.check("healthy", test.healthy(), test.log())
        for part in (navigation, hostile, tabs, popup, opener, interrupted, restart, windows, hung):
            print(f"-- {part.__name__}", flush=True)
            try:
                part()
            except Exception as error:  # one broken part must not hide the others
                test.check(f"{part.__name__} finished", False, repr(error))
    finally:
        if test.FAILED:
            print(test.log()[-5000:])
        test.docker("rm", "-f", test.NAME)
        test.docker("volume", "rm", test.VOLUME)
    compare_with_cdp()
    sys.exit(f"failed: {test.FAILED}" if test.FAILED else 0)


if __name__ == "__main__":
    main()
