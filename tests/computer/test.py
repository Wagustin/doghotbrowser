#!/usr/bin/env python3
"""Checks DOGHOT_DRIVER=computer in a container of the image given as argument.

Two names point at this machine: `site`, which the container may open, and
`other`, a private address it must refuse."""
import base64
import concurrent.futures
import http.server
import io
import json
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
NAME = "doghot-computer"
SLEEPER = "doghot-computer-sleeper"
AGENT = "computer-test-agent-token-00000000"
HUMAN = "computer-test-human-token-00000000"
MISSING = "not available with DOGHOT_DRIVER=computer"
PAGES = {
    "/form": """<title>Booking</title><h1>Booking form</h1><p id=w></p>
<label>Guest <input id=g></label> <label>Pass <input type=password value=hunter2secret></label>
<button onclick="r.textContent='sent for '+g.value">Send</button><p id=r></p>
<iframe src="http://other:8000/private"></iframe><iframe src="http://site:8000/inner"></iframe>
<script>w.textContent='webdriver is '+navigator.webdriver</script>""",
    "/inner": "<p>allowed frame text</p>",
    "/private": "<title>Private title</title><p>private frame text</p>",
    "/hop": "<p>leaving</p><script>setTimeout(()=>location='http://other:8000/private',1500)</script>",
    "/hop2": "<p>leaving</p><script>setTimeout(()=>location='http://other:8000/alert',1500)</script>",
    "/alert": "<title>Private title</title><script>alert('private dialog text')</script>",
    "/cookie": """<title>Cookie</title><p id=c></p><script>c.textContent='before: ['+document.cookie+']';
document.cookie='kept=yes; max-age=86400'</script>""",
    "/trap": """<title>Trap</title><p>trap</p><button onclick="document.documentElement.requestFullscreen()">Full</button>
<p style="height:3000px">long</p><script>onkeydown=e=>e.preventDefault()</script>""",
    "/late": "<title>Late</title><p>late</p><script>document.cookie='late=yes; max-age=86400'</script>",
    "/dialogs": """<title>Dialogs</title><p id=o>pending</p>
<button onclick="alert('Plain notice');o.textContent='alert closed'">Alert</button>
<button onclick="o.textContent='confirm '+confirm('Pay now?')">Confirm</button>
<button onclick="o.textContent='prompt '+prompt('Your name?','nobody')">Prompt</button>
<button onclick="onbeforeunload=e=>e.preventDefault();o.textContent='guarded'">Guard</button>""",
    "/onload": "<title>Onload</title><p>onload page</p><script>alert('Loading notice')</script>",
    "/files": "<title>Files</title><a href='/report.csv'>Report</a>",
    "/report.csv": "a,b\n1,2\n",
    "/signin": """<title>Sign in</title><h1>Access</h1>
<form id=f><label>User <input id=u autocomplete=off></label><button>Enter</button></form><p id=m></p>
<script>f.onsubmit=e=>{e.preventDefault();m.textContent='Confirm in the new window';
open('/verify','v','width=600,height=400')}</script>""",
    "/verify": """<title>Verify</title><p>Confirm it is you</p>
<button onclick="opener.location='/home';window.close()">Confirm identity</button>""",
    "/home": """<title>Home</title><h1>SESSION_STARTED</h1>
<button onclick="open('/receipt','r','width=500,height=300')">Open receipt</button><p id=r></p>
<button onclick="open('/verify','a','width=500,height=300');">Same place</button>
<button onclick="open('/asks','b','width=500,height=300')">Open asking</button>
<button onclick="open('/hop','h','width=500,height=300')">Open private</button>
<button onclick="open('/pusher','p','width=500,height=300')">Open pusher</button>
<a href="/second" target=_blank>Second page</a><button onclick="r.textContent='main pressed'">Press</button>""",
    "/receipt": """<title>Receipt</title><p>Receipt number 4471</p>
<script>setTimeout(()=>{opener.document.getElementById('r').textContent='RECEIPT_SHOWN 4471';close()},6000)</script>""",
    "/asks": """<title>Asks</title><p>asking page</p><button onclick="alert('Popup notice')">Tell</button>
<script>onbeforeunload=e=>e.preventDefault()</script>""",
    "/pusher": """<title>Pusher</title><p>pusher text</p>
<button onclick="opener.location='/second'">Push</button><button onclick="location='/inner'">Leave</button>""",
    "/portal": """<title>Portal</title><h1>SESSION_STARTED</h1>
<label for=doc style="border:1px solid #000;padding:6px">Attach document</label>
<input id=doc type=file style="display:none" onchange="show(this)"><p id=d>nothing attached</p>
<p><input type=file aria-label=Seen multiple onchange="show(this)"></p>
<p><input type=file aria-label=Folder webkitdirectory onchange="show(this)"></p>
<button onclick="d.textContent='plain pressed'">Plain</button>
<script>function show(i){d.textContent='RECEIVED '+[...i.files].map(f=>f.name+'='+f.size)}</script>""",
    "/red": """<title>Red</title><body style="margin:0;background:#f00">
<iframe src="http://other:8000/green" style="position:absolute;left:100px;top:100px;width:200px;height:200px;border:0"></iframe>
<iframe src="http://site:8000/green" style="position:absolute;left:400px;top:100px;width:200px;height:200px;border:0"></iframe>""",
    "/green": "<body style='background:#0f0'><p>green frame</p>",
    "/second": "<title>Second</title><p>second page text</p>",
}
FAILED = []


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGES.get(self.path.split("?")[0], "").encode()
        self.send_response(200 if body else 404)
        if self.path.endswith(".csv"):
            self.send_header("Content-Type", "text/csv")
            self.send_header("Content-Disposition", "attachment")
        else:
            self.send_header("Content-Type", "text/html; charset=utf-8")
            body = b"<!doctype html><html lang=en>" + body
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def docker(*args):
    return subprocess.run(["docker", *args], check=True, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout


def start(name, *extra):
    docker("run", "-d", "--name", name, "--shm-size=512m", "--cap-drop", "ALL",
           "--security-opt", "no-new-privileges",
           "--security-opt", f"seccomp={ROOT}/docker/seccomp-doghot.json",
           "--add-host", "site:host-gateway", "--add-host", "other:host-gateway",
           "-e", f"DOGHOT_TOKEN_AGENT={AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={HUMAN}",
           "-e", "DOGHOT_DRIVER=computer", "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site",
           *extra, sys.argv[1])


def wait_healthy(port=7300):
    for _ in range(80):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=2) as reply:
                if reply.status == 200:
                    return
        except OSError:
            pass
        time.sleep(0.5)
    raise SystemExit("the container is not healthy")


def run_script(code, port=7300):
    """Runs a Code Mode script and returns the whole answer as text."""
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/mcp",
        json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": "execute", "arguments": {"code": code}}}).encode(),
        {"Authorization": f"Bearer {AGENT}", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=70) as reply:
        return reply.read().decode()


script = run_script


def human(path, port=7300):
    """Asks for something only a person may do."""
    request = urllib.request.Request(f"http://127.0.0.1:{port}{path}", b"",
                                     {"Authorization": f"Bearer {HUMAN}"})
    with urllib.request.urlopen(request, timeout=10) as reply:
        return reply.read().decode()


def check(what, ok, seen=""):
    # One write, because two threads report.
    detail = "" if ok else "\n      " + str(seen)[:2000]
    sys.stdout.write(("ok    " if ok else "FAIL  ") + what + detail + "\n")
    sys.stdout.flush()
    if not ok:
        FAILED.append(what)


def processes(name=NAME):
    """Command line, PID namespace depth and seccomp filters of each Chromium process."""
    listing = docker(
        "exec", name, "sh", "-c",
        "for p in /proc/[0-9]*; do [ \"$(cat $p/comm 2>/dev/null)\" = chromium ] || continue; "
        "tr '\\0' ' ' < $p/cmdline; echo; grep -E '^(NSpid|Seccomp_filters)' $p/status; echo ==; done")
    out = []
    for entry in listing.split("==\n"):
        lines = [line for line in entry.split("\n") if line.strip()]
        if len(lines) >= 3:
            status = dict(line.split(":", 1) for line in lines[-2:])
            out.append((lines[0], len(status["NSpid"].split()), int(status["Seccomp_filters"])))
    return out


def until(code, wanted, script=run_script, seconds=10):
    """Repeats a script until its answer has `wanted`; returns the last answer."""
    deadline = time.time() + seconds
    while True:
        seen = script(code)
        if wanted in seen or time.time() > deadline:
            return seen
        time.sleep(0.5)


def dialogs():
    read = "return doghot.read();"

    def press(name):
        script("return doghot.try(() => doghot.click({role: 'button', name: '" + name + "'}));")

    seen = script("return doghot.dialog(true);")
    check("no dialog to answer is an error", "no JavaScript dialog is open" in seen, seen)
    script("return doghot.navigate('http://site:8000/dialogs');")
    for button, kind, message, answer, result in (
            ("Alert", "alert", "Plain notice", "true", "alert closed"),
            ("Confirm", "confirm", "Pay now?", "false", "confirm false"),
            ("Confirm", "confirm", "Pay now?", "true", "confirm true"),
            ("Prompt", "prompt", "Your name?", "true, 'Ana Ñu'", "prompt Ana Ñu"),
            ("Prompt", "prompt", "Your name?", "false", "prompt null")):
        press(button)
        seen = until(read, "JavaScript dialog open")
        check(f"{kind} is reported",
              f"JavaScript dialog open: {kind}" in seen and message in seen, seen)
        time.sleep(2)
        seen = script("return doghot.navigate('http://site:8000/inner');") + script(read)
        check(f"{kind} stays open until answered", seen.count("JavaScript dialog open") >= 2, seen)
        answered = script(f"return doghot.dialog({answer});")
        seen = until(read, result)
        check(f"dialog({answer}) answers the {kind}", result in seen, answered + seen)

    press("Guard")
    until(read, "guarded")
    seen = script("return doghot.reset();") + script("return doghot.url();")
    check("reset leaves a page that asks to stay", "reset to about:blank" in seen and "8000" not in seen, seen)
    script("return doghot.navigate('http://site:8000/dialogs');")
    press("Guard")
    until(read, "guarded")
    leave = "return doghot.navigate('http://site:8000/inner');"
    seen = script(leave)
    check("beforeunload is reported", "JavaScript dialog open: beforeunload" in seen, seen)
    script("return doghot.dialog(false);")
    seen = until(read, "guarded")
    check("dismissing beforeunload stays on the page", "guarded" in seen, seen)
    script(leave)
    script("return doghot.dialog(true);")
    seen = until(read, "allowed frame text")
    check("accepting beforeunload leaves the page", "allowed frame text" in seen, seen)

    seen = script("return doghot.navigate('http://site:8000/onload');")
    check("a dialog while loading is reported", "Loading notice" in seen, seen)
    script("return doghot.dialog(true);")
    seen = until(read, "onload page")
    check("the page loads after its dialog", "onload page" in seen, seen)


def browser_controls():
    trap = "doghot.navigate('http://site:8000/trap');"
    leave = "return doghot.navigate('http://site:8000/inner');"
    seen = script(trap + "doghot.scroll(600, {at: '500,400'}); doghot.wait(800); return doghot.click('500,60');")
    check("the toolbar is not clicked on a scrolled page", "outside the web page" in seen, seen)
    seen = script("return doghot.drag('300,300', '500,60');")
    check("nothing is dropped on the toolbar", "outside the web page" in seen, seen)
    seen = script(leave) + script("return doghot.read();")
    check("a page that takes every key can be left", "allowed frame text" in seen, seen)
    seen = script(trap + "doghot.click({role: 'button', name: 'Full'}); doghot.wait(1500);" + leave)
    seen += script("return doghot.read();")
    check("a full screen page can be left", "allowed frame text" in seen, seen)
    seen = script("for (let i = 0; i < 14; i++) { doghot.key('shift+Tab');"
                  "const r = doghot.try(() => doghot.type('z')); if (!r.ok) return r; } return 'typed';")
    check("nothing is typed in the address bar", "address bar has the keyboard" in seen, seen)
    seen = script("return doghot.key('Return');")
    check("the address bar is not submitted", "address bar has the keyboard" in seen, seen)
    seen = script("doghot.click('500,400'); return doghot.type('z');")
    check("typing works again after a click on the page", "typed 1" in seen, seen)


def windows():
    read = "return doghot.read();"

    def press(name, role="button"):
        return script("return doghot.click({role: '" + role + "', name: '" + name + "'});")

    def tabs():
        text = json.loads(script("return doghot.tabs.list();"))["result"]["content"][0]["text"]
        while isinstance(text, str):
            text = json.loads(text)
        found = text.get("result", text)
        return found if isinstance(found, list) else found["targetInfos"]

    def go_to(address, seconds=10):
        """Activates the tab with that address."""
        deadline = time.time() + seconds
        while time.time() < deadline:
            for index, tab in enumerate(tabs()):
                if address in tab["url"]:
                    return script(f"return doghot.tabs.activate({index});")
            time.sleep(0.5)
        return f"no tab with {address}: {tabs()}"

    script("return doghot.navigate('http://site:8000/signin');")
    seen = script("doghot.fill({role: 'textbox', name: 'User'}, 'ana');"
                  "return doghot.click({role: 'button', name: 'Enter'});")
    check("a click reports the window it opened", "newTabs" in seen and "/verify" in seen, seen)
    seen = until(read, "Confirm in the new window")
    check("the page is read with a popup open", "Confirm in the new window" in seen, seen)
    seen = go_to("/verify") + script(read)
    check("the popup is read", "Confirm it is you" in seen, seen)
    seen = script("return doghot.title() + '|' + doghot.url();")
    check("title and url are of the popup", "Verify|http://site:8000/verify" in seen, seen)
    seen = press("Confirm identity") + until(read, "SESSION_STARTED")
    check("the opener goes on after the popup closes itself", "SESSION_STARTED" in seen, seen)
    check("the popup is no longer listed", len(tabs()) == 1, tabs())

    press("Open receipt")
    seen = press("Press") + until(read, "main pressed")
    check("the opener can be clicked with a popup open", "main pressed" in seen, seen)
    seen = until(read, "RECEIPT_SHOWN 4471", seconds=15)
    check("a popup that closes by itself is no trouble", "RECEIPT_SHOWN 4471" in seen, seen)

    press("Same place")
    press("Open receipt")
    seen = go_to("/verify") + script(read)
    check("two popups in the same place are told apart",
          "Confirm it is you" in seen and "Receipt number" not in seen, seen)
    seen = press("Confirm identity") + until(read, "SESSION_STARTED")
    check("the right one of the two is clicked", "SESSION_STARTED" in seen, seen)
    script("return doghot.reset();")

    script("return doghot.navigate('http://site:8000/home');")
    press("Same place")
    go_to("/verify")
    seen = script("return doghot.reset();") + script(read) + script("return doghot.url();")
    check("reset works in a popup", "reset to about:blank" in seen and "about:blank" in seen
          and "more than one" not in seen, seen)
    listed = str(tabs())
    check("reset closes the popup", "/verify" not in listed, listed)

    script("return doghot.navigate('http://site:8000/home');")
    press("Open asking")
    go_to("/asks")
    script("return doghot.try(() => doghot.click({role: 'button', name: 'Tell'}));")
    seen = until(read, "Popup notice")
    check("a dialog of a popup is reported", "Popup notice" in seen, seen)
    index = next((i for i, tab in enumerate(tabs()) if tab["attached"]), -1)
    seen = script(f"return doghot.tabs.close({index});")
    check("a popup with a dialog that asks to stay is closed",
          "tabs close" in seen and "/asks" not in str(tabs()), seen + str(tabs()))
    seen = until(read, "SESSION_STARTED")
    check("the opener is read after closing the popup", "SESSION_STARTED" in seen, seen)

    press("Open pusher")
    seen = go_to("/pusher") + press("Push")
    time.sleep(1)
    index = next((i for i, tab in enumerate(tabs()) if not tab["attached"]), -1)
    seen += script(f"return doghot.tabs.activate({index});") + until(read, "second page text")
    check("a popup can move the page that opened it", "second page text" in seen, seen)
    seen = go_to("/pusher") + press("Leave") + until(read, "allowed frame text")
    check("a popup can move by itself", "allowed frame text" in seen, seen + str(tabs()))
    script("return doghot.reset();")
    script("return doghot.navigate('http://site:8000/home');")

    press("Open private")
    seen = go_to("/hop") + script("doghot.wait(3000); return doghot.read();")
    seen += until(read, "blocked", seconds=5)
    check("a popup that goes to a private address is closed",
          "blocked" in seen and "private frame text" not in seen, seen)
    check("no private address is left open", "other:8000" not in str(tabs()), tabs())
    seen = go_to("/home") + script(read)
    check("the opener is still there", "SESSION_STARTED" in seen, seen)

    seen = press("Second page", "link")
    seen += go_to("/second") + script(read)
    check("a link opens a tab that can be read", "second page text" in seen, seen)
    seen = go_to("/home") + script(read)
    check("back to the first tab", "SESSION_STARTED" in seen and "second page text" not in seen, seen)
    seen = script("return doghot.tabs.new('http://site:8000/inner');") + script(read)
    check("a tab is opened", "opened tab" in seen and "allowed frame text" in seen, seen)
    seen = script("return doghot.tabs.new('http://other:8000/private');")
    check("a tab with a private address is refused", "blocked" in seen, seen)
    script("return doghot.reset();")
    check("reset leaves one tab", len(tabs()) == 1, tabs())


def lost_bus():
    script("return doghot.navigate('http://site:8000/inner');")
    # The bus the accessibility tree travels on, not the session one.
    docker("exec", NAME, "sh", "-c",
           "for p in /proc/[0-9]*; do tr '\\0' ' ' < $p/cmdline 2>/dev/null | grep -q 'dbus.*accessibility.conf' "
           "&& [ $p != /proc/$$ ] && kill ${p#/proc/}; done; true")
    seen = until("return doghot.navigate('http://site:8000/form').title;", "Booking", seconds=90)
    log = docker("logs", NAME)
    check("the browser is read again after its bus ended", "Booking" in seen, seen + log[-1500:])
    check("the bus did end", "accessibility bus closed the connection" in log, log[-1500:])


def downloads():
    seen = script("return doghot.downloads();")
    check("no downloads at first", "report" not in seen and MISSING not in seen, seen)
    script("doghot.navigate('http://site:8000/files');"
           "return doghot.click({role: 'link', name: 'Report'});")
    seen = until("return doghot.downloads().map(f => f.name + '=' + f.size);", "report.csv=8")
    check("a download is listed with its size", "report.csv=8" in seen, seen)
    check("a download is listed without its path", "/data" not in seen, seen)
    seen = script("return doghot.read();")
    check("the page can be read after a download", "Report" in seen, seen)


def uploads():
    read = "return doghot.read();"
    folder = "/data/state/uploads"
    docker("exec", NAME, "sh", "-c",
           f"mkdir -p {folder}/sub && cd {folder} && printf 12345 > report.txt && printf 1 > report.txt.bak "
           "&& printf 1234567 > 'sub/Año 2026 (final).pdf' && printf secret > /data/state/outside.txt "
           "&& ln -s /data/state/outside.txt link.txt")

    def upload(path, target="{role: 'button', name: 'Seen'}", script=script):
        if target.startswith("{"):
            target = f"'#' + doghot.find({target}).id"
        return script(f"return doghot.upload({target}, {json.dumps(path)});")

    def fresh():
        script("return doghot.navigate('http://site:8000/portal');")

    fresh()
    # The label hides its input, so it is found by its text.
    seen = script("return doghot.view();")
    where = "(() => { const v = doghot.viewJson({}); const t = v.text.find(t => t.text.includes('Attach')); " \
            "return (t.x + 20) + ',' + (t.y + 5); })()"
    seen += upload("report.txt", where) + until(read, "RECEIVED")
    check("a file is attached through a label", "RECEIVED report.txt=5" in seen, seen)
    fresh()
    seen = upload("sub/Año 2026 (final).pdf") + until(read, "RECEIVED")
    check("a name with spaces and accents is attached", "RECEIVED Año 2026 (final).pdf=7" in seen, seen)
    fresh()
    seen = upload("report.txt", "'file:0'") + until(read, "RECEIVED")
    check("a visible input is attached by number", "RECEIVED report.txt=5" in seen, seen)
    fresh()
    for path in ("../outside.txt", "/data/state/outside.txt", "link.txt", "sub", "none.txt"):
        seen = upload(path) + script(read)
        check(f"{path} is not attached", "nothing attached" in seen
              and ("inside the upload dir" in seen or "cannot open" in seen), seen)
    seen = upload("report.txt", "{role: 'button', name: 'Plain'}") + script(read)
    check("a target that asks for no file is an error",
          "opened no file chooser" in seen and "plain pressed" in seen, seen)
    fresh()
    seen = upload("report.txt", "{role: 'button', name: 'Folder'}")
    check("a folder chooser is closed with an error",
          "asks for something else" in seen and "the file chooser was closed" in seen, seen)
    seen = script(read)
    check("the page can be used after that", "nothing attached" in seen, seen)

    press = "return doghot.try(() => doghot.click({role: 'button', name: 'Seen'}));"
    script(press)
    seen = until(read, "file chooser is open")
    check("a click that opens the chooser is reported", "file chooser is open" in seen, seen)
    for what, code in (("text", "doghot.type('/data/state/outside.txt\\n')"), ("a key", "doghot.key('Return')"),
                       ("a click", "doghot.click('640,400')"), ("accepting", "doghot.dialog(true)"),
                       ("navigating", "doghot.navigate('http://site:8000/inner')")):
        seen = script(f"return {code};")
        check(f"the chooser takes no {what}", "file chooser is open" in seen, seen)
    seen = script("return doghot.dialog(false);") + script(read)
    check("the chooser is dismissed", "dismissed" in seen and "nothing attached" in seen, seen)
    # The button still has the focus, so the line break opens the chooser.
    seen = script("return doghot.type('\\n' + 'x'.repeat(400) + '/data/state/outside.txt\\n');")
    time.sleep(2)
    script("return doghot.try(() => doghot.dialog(false));")
    seen += script(read)
    check("text typed while the chooser opens does not reach it", "nothing attached" in seen, seen)
    script(press)
    until(read, "file chooser is open")
    seen = upload("report.txt", "'file:0'") + until(read, "RECEIVED")
    check("upload works with a chooser left open", "RECEIVED report.txt=5" in seen, seen)
    script(press)
    seen = until(read, "file chooser is open")
    human("/control")
    time.sleep(2)
    human("/release")
    after = script(read)
    check("a person who takes the control finds no chooser", "file chooser is open" in seen
          and "SESSION_STARTED" in after and "file chooser is open" not in after, seen + after)
    script(press)
    until(read, "file chooser is open")
    seen = script("return doghot.reset();") + script("return doghot.url();")
    check("reset closes the chooser", "reset to about:blank" in seen and "portal" not in seen, seen)


def picture():
    """The screenshot of the page, or the answer when there is none."""
    request = urllib.request.Request(
        "http://127.0.0.1:7300/mcp",
        json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": "view", "arguments": {"mode": "screenshot"}}}).encode(),
        {"Authorization": f"Bearer {AGENT}", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=70) as reply:
        answer = json.load(reply)
    for part in answer.get("result", {}).get("content", []):
        if part["type"] == "image":
            return Image.open(io.BytesIO(base64.b64decode(part["data"]))).convert("RGB")
    return json.dumps(answer)


def screenshots():
    script("return doghot.navigate('http://site:8000/red');")
    until("return doghot.read();", "green frame")
    time.sleep(1)
    image = picture()
    if isinstance(image, str):
        check("a screenshot is taken", False, image)
        return

    def near(point, colour):
        return all(abs(a - b) < 12 for a, b in zip(image.getpixel(point), colour))

    size = image.size
    check("the screenshot is only the page", size[0] <= 1280 and 500 < size[1] < 780
          and near((2, 2), (255, 0, 0)) and near((size[0] - 20, size[1] - 3), (255, 0, 0)),
          (size, image.getpixel((2, 2))))
    check("an allowed frame is in the screenshot", near((500, 250), (0, 255, 0)), image.getpixel((500, 250)))
    check("a private frame is painted over", near((200, 200), (0, 0, 0)) and near((90, 200), (255, 0, 0)),
          image.getpixel((200, 200)))
    script("return doghot.navigate('http://site:8000/dialogs');")
    script("return doghot.try(() => doghot.click({role: 'button', name: 'Alert'}));")
    until("return doghot.read();", "JavaScript dialog open")
    seen = picture()
    check("no screenshot with a dialog open", "JavaScript dialog open" in str(seen), seen)
    script("return doghot.dialog(true);")
    script("return doghot.navigate('http://site:8000/hop');")
    time.sleep(3)
    seen = picture()
    check("no screenshot of a private page", "blocked" in str(seen), seen)


def asleep():
    for _ in range(60):
        with urllib.request.urlopen("http://127.0.0.1:7400/healthz", timeout=2) as reply:
            if json.load(reply).get("rest", {}).get("hibernated") and not processes(SLEEPER):
                return True
        time.sleep(1)
    return False


def hibernation():
    def script(code):
        return run_script(code, 7400)

    start(SLEEPER, "-p", "127.0.0.1:7400:7300",
          "-e", "DOGHOT_REST_LIGHT_AFTER=5s", "-e", "DOGHOT_REST_DEEP_AFTER=15s")
    wait_healthy(7400)
    # Set right before sleeping: Chromium only writes cookies every 30 seconds.
    script("return doghot.navigate('http://site:8000/late');")
    check("hibernates", asleep())
    seen = docker("logs", SLEEPER)
    check("hibernation closes the window", "did not quit" not in seen, seen[-1500:])
    seen = script("return doghot.title();")
    check("wakes on the same page", "Late" in seen, seen)
    seen = script("doghot.navigate('http://site:8000/cookie'); return doghot.read();")
    check("the cookie survived hibernation", "late=yes" in seen, seen)
    script("doghot.navigate('http://site:8000/signin');"
           "return doghot.click({role: 'button', name: 'Enter'});")
    check("hibernates with a popup open", asleep())
    seen = docker("logs", SLEEPER)
    check("hibernation closes both windows", "did not quit" not in seen, seen[-1500:])
    seen = until("return doghot.title();", "Sign in", script)
    check("wakes on the page that opened the popup", "Sign in" in seen, seen)
    script("return doghot.navigate('http://site:8000/onload');")
    check("hibernates with a dialog open", asleep())
    seen = script("return doghot.navigate('http://site:8000/inner');")
    if "JavaScript dialog open" in seen:
        # The restored page opened it again.
        script("return doghot.dialog(true);")
        script("return doghot.navigate('http://site:8000/inner');")
    seen = until("return doghot.read();", "allowed frame text", script)
    check("wakes after that", "allowed frame text" in seen, seen)
    seen = docker("exec", SLEEPER, "sh", "-c", "cat /proc/[0-9]*/comm 2>/dev/null; true")
    check("the buses of earlier browsers are gone", seen.split().count("dbus-daemon") == 2, seen)


def main():
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    # In parallel: it mostly waits for the browser to be idle.
    sleeper = concurrent.futures.ThreadPoolExecutor().submit(hibernation)

    start(NAME, "-p", "127.0.0.1:7300:7300")
    wait_healthy()

    seen = script("doghot.navigate('http://site:8000/form'); return doghot.read();")
    check("navigate and read", "Booking form" in seen, seen)
    check("navigator.webdriver is false", "webdriver is false" in seen, seen)
    check("allowed frame is read", "allowed frame text" in seen, seen)
    check("private frame is left out", "private frame text" not in seen and "omitted" in seen, seen)
    check("no password in read", "Booking" in seen and "hunter2" not in seen, seen)
    seen = script("return doghot.find({role: 'button', name: 'Send'}).name;")
    check("find a button", "Send" in seen and "no element" not in seen, seen)
    seen = script("return doghot.findAll({role: 'textbox'});")
    check("no password in find", "Pass" in seen and "hunter2" not in seen, seen)
    seen = script("doghot.fill({role: 'textbox', name: 'Guest'}, 'Ana Lee');"
                  "doghot.click({role: 'button', name: 'Send'}); return doghot.read();")
    check("fill and click", "sent for Ana Lee" in seen, seen)
    windows()
    dialogs()
    browser_controls()
    downloads()
    uploads()
    screenshots()

    seen = script("return doghot.navigate('http://other:8000/private');")
    check("navigate to a private address is refused", "blocked" in seen, seen)
    seen = script("doghot.navigate('http://site:8000/hop'); doghot.wait(3000); return doghot.read();")
    check("read after moving to a private address is refused",
          "blocked" in seen and "private frame text" not in seen, seen)
    seen = script("doghot.navigate('http://site:8000/hop2'); doghot.wait(3000); return 1;")
    seen += script("return doghot.read();")
    check("a dialog of a private page is refused",
          "blocked" in seen and "private dialog text" not in seen, seen)
    seen = script("return doghot.title() + '|' + doghot.url();")
    check("the private page was closed", "Private title" not in seen and "about:blank" in seen, seen)

    seen = script("return doghot.navigate('about:blank');")
    check("navigate to a blank page", "about:blank" in seen and "timed out" not in seen, seen)
    seen = script("return doghot.navigate('http://site:9/');")
    check("a failed navigation is an error", "navigate failed" in seen or "timed out" in seen, seen)

    found = processes()
    lines = "\n".join(line for line, _, _ in found)
    check("no debugging flag", found and "remote-debugging" not in lines, lines)
    check("no flag against the sandbox", found and "no-sandbox" not in lines, lines)
    renderers = [p for p in found if "--type=renderer" in p[0]]
    main_filters = min((p[2] for p in found if "--type=" not in p[0]), default=99)
    check("renderers have their own PID namespace and seccomp filter",
          renderers and all(p[1] >= 2 and p[2] > main_filters for p in renderers),
          [(p[0][:80], p[1], p[2]) for p in found])

    seen = script("doghot.navigate('http://site:8000/cookie'); return doghot.read();")
    check("no cookie at first", "before: []" in seen, seen)
    docker("stop", "-t", "10", NAME)
    seen = docker("logs", NAME)
    check("Chromium quit by closing its window", "did not quit" not in seen, seen[-1500:])
    docker("start", NAME)
    wait_healthy()
    seen = script("doghot.navigate('http://site:8000/cookie'); return doghot.read();")
    check("the last cookie survived", "before: [kept=yes]" in seen, seen)

    lost_bus()
    sleeper.result()

    if FAILED:
        raise SystemExit(f"{len(FAILED)} checks failed")


if __name__ == "__main__":
    main()
