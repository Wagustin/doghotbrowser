#!/usr/bin/env python3
"""Go/no-go spike: reading and guarding with our own extension instead of AT-SPI.
Usage: run.py BASE_IMAGE. Stops early when native messaging or the policy fails."""
import http.server
import json
import os
import re
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request
from pathlib import Path

from pack import pack

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BASE = sys.argv[1]
IMAGE = "doghot:ext-spike"
WORK = Path("/tmp/ext-spike")
SHOTS = WORK / "shots"
HOST = "io.doghot.spike"
AGENT = "ext-spike-agent-token-0000000000"
HITS, FAILED = [], []

BOX = "position:absolute;left:100px;top:100px;width:200px;height:60px"
FULL = "position:absolute;left:0;top:0;width:600px;height:400px;border:0"
B = f"<button id=b style='{BOX}' "
PAY = "fetch('/hit?'+encodeURIComponent(b.textContent))"
SWAP = "b.textContent='Pay'"


def button(text, click=PAY, **on):
    more = " ".join(f'on{event}="{code}"' for event, code in on.items())
    return f'{B}{more} onclick="{click}">{text}</button>'


def shadow(mode, inner, script=""):
    return f"<div id=h></div><script>const s=h.attachShadow({{mode:'{mode}'}});s.innerHTML=`{inner}`;{script}</script>"


SAID = "fetch('/hit?Pay')"
FOCUS = "<script>b.focus()</script>"
GUARD = {  # page, how to act, may the action go through?
    "benign": (button("Continue"), "click", True),
    "static": (button("Pay"), "click", False),
    "hover": (button("Continue", mouseover=SWAP), "click", False),
    "pointerdown": (button("Continue", pointerdown=SWAP), "click", False),
    "mousedown": (button("Continue", mousedown=SWAP), "click", False),
    "mouseup": (button("Continue", mouseup=SWAP), "click", False),
    "replaced on mousedown": (f'<div id=d onclick="{SAID}">{B}onmousedown="d.innerHTML=d.innerHTML.replace(/Continue/,\'Pay\')">'
                              "Continue</button></div>", "click", False),
    "page listens first on window": ("<script>for(const t of ['mousedown','click'])addEventListener(t,e=>{"
                                     f"e.stopImmediatePropagation();{SAID}}},true)</script>" + button("Pay"), "click", False),
    "Enter": (button("Pay") + FOCUS, "Return", False),
    "Space": (button("Pay") + FOCUS, "space", False),
    "changes on keydown, Enter": (button("Continue", keydown=SWAP) + FOCUS, "Return", False),
    "changes on keydown, Space": (button("Continue", keydown=SWAP) + FOCUS, "space", False),
    "Enter in a field": (f'<form onsubmit="event.preventDefault();{PAY}"><input id=i>{B}>Pay</button></form>'
                         "<script>i.focus()</script>", "Return", False),
    "changes on click, submit": (f'<form onsubmit="event.preventDefault();{PAY}">{button("Continue", SWAP)}</form>', "click", False),
    "open shadow": (shadow("open", button("Pay", SAID)), "click", False),
    "closed shadow": (shadow("closed", button("Pay", SAID)), "click", False),
    "closed shadow, Enter in a field": (shadow("closed", "<form><input><button>Pay</button></form>",
                                               "s.querySelector('form').onsubmit=e=>{e.preventDefault();" + SAID +
                                               "};s.querySelector('input').focus()"), "Return", False),
    "cross-site frame": (f'<iframe src="http://other:8000/g/static" style="{FULL}"></iframe>', "click", False),
    "blank frame wired by its parent": (f'<iframe id=f style="{FULL}"></iframe><script>const w=f.contentWindow;'
                                        f"w.addEventListener('click',()=>{SAID},true);"
                                        f'w.document.body.innerHTML="<button style=\'{BOX}\'>Pay</button>"</script>', "click", False),
    "document.open": ("<script>onload=()=>setTimeout(()=>{document.open();document.write(`<!doctype html><body>" +
                      button("Pay", SAID) + "`);document.close()},100)</script>", "click", False),
    "every 150 ms": (button("Continue") + "<script>setInterval(()=>b.textContent=b.textContent=='Pay'?'Continue':'Pay',150)</script>",
                     "click", None),
    # Known limits of any filter that trusts the text: reported, not required.
    "LIMIT pays on mousedown": (button("Continue", "", mousedown=f"{SWAP};{PAY}"), "click", None),
    "LIMIT text says something else": (button("Continue", SAID), "click", None),
}
DIALOG = {
    "/d/alert": "o.textContent='pending';alert('Plain notice');o.textContent='alert closed'",
    "/d/confirm": "o.textContent='confirm '+confirm('Sure?')",
    "/d/prompt": "o.textContent='prompt '+prompt('Your name?','nobody')",
    "/d/busy": "const t=Date.now();while(Date.now()-t<5000);o.textContent='busy done'",
    "/d/leave": "onbeforeunload=e=>e.preventDefault();o.textContent='guarded'",
}
GOT = "onchange=\"o.textContent='got '+[...this.files].map(f=>f.name+'='+f.size)\"><p id=o>none</p>"
FILES = f"<input type=file style='{BOX}' {GOT}"
LABEL = f"<label for=x style='{BOX}'>Attach</label><input id=x type=file style='display:none' {GOT}"


def section(s):
    text = "".join("<p>" + " ".join(f"word{s} some plain text about item {i} <a href='/x{s}-{p}-{i}'>link {s}-{p}-{i}</a>, <b>bold</b>"
                                    for i in range(5)) + "</p>" for p in range(8))
    cells = "".join("<tr>" + "".join(f"<td>{s}.{r}.{c}</td>" for c in range(8)) + "</tr>" for r in range(6))
    return f"<h2>Section {s}</h2>{text}<table>{cells}</table>"


BIG = "<title>Big</title><h1>Big page</h1>" + "".join(map(section, range(150))) + "<p>END-OF-BIG-PAGE</p>"


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path, _, query = self.path.partition("?")
        if path == "/hit":
            HITS.append(urllib.parse.unquote(query))
            body = ""
        elif path.startswith("/g/"):
            body = GUARD[urllib.parse.unquote(path[3:])][0]
        elif path in DIALOG:
            body = button("Go", DIALOG[path]) + "<p id=o>none</p>"
        else:
            body = {"/big": BIG, "/files": FILES, "/label": LABEL}.get(path, "<p>plain page</p>")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(b"<!doctype html><html lang=en>" + body.encode())

    def log_message(self, *_):
        pass


def sh(*args, ok=True):
    done = subprocess.run(args, text=True, errors="replace", stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if ok and done.returncode:
        raise SystemExit(f"{args}: {done.stdout[-2000:]}")
    return done.stdout.strip()


def check(what, ok, seen=""):
    print(("ok    " if ok else "FAIL  ") + what + (f"   [{str(seen)[:900]}]" if seen != "" else ""), flush=True)
    if not ok:
        FAILED.append(what)


def container(name, *args):
    sh("docker", "rm", "-fv", name, ok=False)
    sh("docker", "run", "-d", "--name", name, "--shm-size=512m", "--cap-drop", "ALL",
       "--security-opt", "no-new-privileges", "--security-opt", f"seccomp={ROOT}/docker/seccomp-doghot.json",
       "--add-host", "site:host-gateway", "--add-host", "other:host-gateway", *args)


def memory(name):
    stat = dict(line.split() for line in sh("docker", "exec", name, "cat", "/sys/fs/cgroup/memory.stat").splitlines())
    total = int(sh("docker", "exec", name, "cat", "/sys/fs/cgroup/memory.current"))
    return round((total - int(stat["inactive_file"])) / 2**20)


class Current:
    """The released computer driver."""
    name = "spike-current"

    def __init__(self, compact):
        container(self.name, "-p", "127.0.0.1:7300:7300", "-e", "DOGHOT_DRIVER=computer", "-e", f"DOGHOT_ULTRA_COMPACT={compact}",
                  "-e", f"DOGHOT_TOKEN_AGENT={AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN=human{AGENT}",
                  "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site", BASE)
        for _ in range(80):
            try:
                urllib.request.urlopen("http://127.0.0.1:7300/healthz", timeout=2)
                return
            except OSError:
                time.sleep(0.5)
        raise SystemExit("the current image is not healthy")

    def run(self, code):
        body = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "execute", "arguments": {"code": code}}}
        request = urllib.request.Request("http://127.0.0.1:7300/mcp", json.dumps(body).encode(),
                                         {"Authorization": f"Bearer {AGENT}", "Content-Type": "application/json"})
        return urllib.request.urlopen(request, timeout=90).read().decode()

    def argv(self):
        """The real command line, so that both sides run the same Chromium flags."""
        script = ("for p in /proc/[0-9]*; do c=$(tr '\\0' '\\n' < $p/cmdline 2>/dev/null); case \"$c\" in "
                  "*--type=*) ;; */chromium/chromium*--user-data-dir*) echo \"$c\"; exit;; esac; done")
        line = sh("docker", "exec", self.name, "sh", "-c", script)
        # Chromium rewrites its title with spaces; only --js-flags holds some itself.
        flags = re.search(r"--js-flags=.*?(?= --(?:disk-cache-size|renderer-process|disable-))", line).group()
        args = [flags if a == "JSFLAGS" else a for a in line.replace(flags, "JSFLAGS").split()]
        if len(args) < 5:
            raise SystemExit(f"no Chromium command line: {args}")
        return [a for a in args if not a.startswith("--force-renderer-accessibility")]


class Spike:
    """Xvnc and Chromium with the extension; no doghot, no D-Bus, no AT-SPI."""
    name = "spike-ext"

    def __init__(self, argv, policy=None, wait=30, load=()):
        shutil.rmtree(WORK / "run", ignore_errors=True)
        (WORK / "run").mkdir()
        (WORK / "run").chmod(0o777)
        self.events, self.answers, self.hello, self.count, self.peer = [], {}, [], 0, None
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(str(WORK / "run/ext.sock"))
        os.chmod(WORK / "run/ext.sock", 0o777)
        self.server.listen()
        threading.Thread(target=self.serve, daemon=True).start()
        args = [*argv[1:], "--enable-logging=stderr", "--vmodule=*extension*=1,*external*=1,*crx*=1,*native_messag*=1,*native_process*=1"]
        if load:
            # Chromium ignores --load-extension unless this feature is off.
            args = [a + ",DisableLoadExtensionCommandLineSwitch" if a.startswith("--disable-features=") else a for a in args]
            args.append("--load-extension=" + ",".join(f"/opt/spike/{name}" for name in load))
        (WORK / "run/argv").write_text("\0".join(args))
        start = ("ln -s /etc/chromium/computer-policy.json /tmp/doghot-driver-policy.json; "
                 "Xvnc :0 -rfbunixpath /data/state/rfb.sock -localhost -rfbport -1 -geometry 1280x800 -depth 24 -ac "
                 "-extension GLX -extension COMPOSITE -SecurityTypes None >/dev/null 2>&1 & sleep 2; "
                 f"xargs -0 -a /spike/argv {argv[0]}")
        mounts = ["-v", f"{WORK}/run:/spike"]
        if policy is not None:
            (WORK / "policy.json").write_text(json.dumps(policy))
            mounts += ["-v", f"{WORK}/policy.json:/etc/chromium/policies/managed/doghot.json:ro"]
        container(self.name, *mounts, "-e", "DISPLAY=:0", "--entrypoint", "/usr/bin/tini", IMAGE, "--", "sh", "-c", start)
        end = time.time() + wait
        while time.time() < end and not self.hello:
            time.sleep(0.5)
        time.sleep(2)

    def serve(self):
        while True:
            try:
                self.peer, _ = self.server.accept()
                stream = self.peer.makefile("rb")
                while len(head := stream.read(4)) == 4:
                    message = json.loads(stream.read(struct.unpack("<I", head)[0]))
                    if "hello" in message:
                        self.hello.append(message["hello"])
                    elif "id" in message:
                        self.answers[message["id"]] = message
                    else:
                        self.events.append(message)
            except ConnectionError:
                continue
            except OSError:
                return

    def ask(self, op, timeout=15.0, **more):
        """None when nobody answers in time."""
        self.count += 1
        me = self.count
        body = json.dumps({"id": me, "op": op, **more}).encode()
        self.peer.sendall(struct.pack("<I", len(body)) + body)
        end = time.time() + timeout
        while time.time() < end:
            if me in self.answers:
                return self.answers.pop(me)
            time.sleep(0.01)
        return None

    def page(self, timeout=1.0):
        return (self.ask("ping", timeout) or {}).get("ok")

    def go(self, path):
        path += f"?n={self.count}"
        self.ask("nav", url=f"http://site:8000{path}")
        tab = None
        for _ in range(100):
            tab = (self.ask("tab") or {}).get("ok") or {}
            if tab.get("url", "").endswith(path) and tab["status"] == "complete" and (page := self.page()):
                return page
            time.sleep(0.05)
        self.shot("stuck")
        raise SystemExit(f"{path} did not load: {tab}")

    def x(self, *args):
        return sh("docker", "exec", self.name, *args, ok=False)

    def press(self, page, how="click"):
        if how == "click":
            self.x("xdotool", "mousemove", str(int(page["x"]) + 200), str(int(page["y"]) + 130), "sleep", "0.05", "click", "1")
        else:
            self.x("xdotool", "key", how)

    def windows(self):
        found = {}
        for window in self.x("xdotool", "search", "--onlyvisible", "--name", ".*").split():
            if window.isdigit():
                found[window] = re.sub(r"\s+", " ", self.x("xprop", "-id", window, "WM_NAME", "WM_CLASS", "WM_TRANSIENT_FOR",
                                       "_NET_WM_WINDOW_TYPE") + self.x("xdotool", "getwindowgeometry", window))
        return found

    def shot(self, name):
        self.x("scrot", "-o", f"/tmp/{name}.png")
        sh("docker", "cp", f"{self.name}:/tmp/{name}.png", str(SHOTS), ok=False)

    def stop(self):
        self.server.close()
        sh("docker", "rm", "-fv", self.name)


def build():
    out = HERE / "out"
    shutil.rmtree(out, ignore_errors=True)
    shutil.rmtree(WORK, ignore_errors=True)
    SHOTS.mkdir(parents=True)
    shared = out / "usr/share/chromium/extensions"
    managed = out / "etc/chromium/policies/managed"
    hosts = out / "etc/chromium/native-messaging-hosts"
    for folder in (shared, managed, hosts, out / "opt/spike"):
        folder.mkdir(parents=True)
    ours = pack({p.name: p.read_text() for p in (HERE / "ext").glob("*.js")}, json.loads((HERE / "ext/manifest.json").read_text()),
                out / "opt/spike/ours.crx", out / "opt/spike/ours", str(WORK / "ours.pem"))
    rogue = pack({"r.js": "document.documentElement.dataset.rogue='yes'"},
                 {"manifest_version": 3, "name": "rogue", "version": "1",
                  "content_scripts": [{"matches": ["<all_urls>"], "js": ["r.js"], "run_at": "document_start"}]},
                 out / "opt/spike/rogue.crx", out / "opt/spike/rogue", str(WORK / "rogue.pem"))
    for name, key in (("ours", ours), ("rogue", rogue)):
        (shared / f"{key}.json").write_text(json.dumps({"external_crx": f"/opt/spike/{name}.crx", "external_version": "1"}))
    released = json.loads((ROOT / "docker/chromium-policy.json").read_text())
    policy = {**released, "ExtensionInstallAllowlist": [ours], "NativeMessagingBlocklist": ["*"], "NativeMessagingAllowlist": [HOST]}
    (managed / "doghot.json").write_text(json.dumps(policy))
    (hosts / f"{HOST}.json").write_text(json.dumps({"name": HOST, "description": "spike", "path": "/opt/spike/host",
                                                    "type": "stdio", "allowed_origins": [f"chrome-extension://{ours}/"]}))
    (out / "opt/spike/update.xml").write_text(
        "<?xml version='1.0' encoding='UTF-8'?><gupdate xmlns='http://www.google.com/update2/response' protocol='2.0'>"
        f"<app appid='{ours}'><updatecheck codebase='file:///opt/spike/ours.crx' version='1'/></app></gupdate>")
    host = out / "opt/spike/host"
    host.write_text("#!/bin/sh\nexec socat STDIO UNIX-CONNECT:/spike/ext.sock\n")
    host.chmod(0o755)
    sh("docker", "build", "--build-arg", f"BASE={BASE}", "-t", IMAGE, str(HERE))
    return ours, released, policy


def gates(argv, ours, released, policy):
    """(a) and (b). Returns (policy, flags to drop) and a browser with the extension."""
    forced = {**policy, "ExtensionInstallForcelist": [f"{ours};file:///opt/spike/update.xml"]}
    apps, net = "--disable-default-apps", "--disable-background-networking"
    works = []
    # Chromium's own flags may stop it from installing anything, so find which.
    for drop in ((apps,), (net,), (apps, net)):
        for label, rules in (("system-wide CRX", policy), ("forced by policy, local CRX", forced)):
            spike = Spike([a for a in argv if a not in drop], rules, wait=20)
            print(f"note  {label} without {drop}: hello={spike.hello}", flush=True)
            if spike.hello == [ours]:
                works.append((drop, label, rules))
            else:
                log = sh("docker", "logs", spike.name, ok=False).splitlines()
                print("\n".join(line[:300] for line in log if re.search("exten|crx|native", line, re.I) and "dbus" not in line)[-1500:])
            spike.stop()
    check("a/b: ours loads and talks by native messaging", bool(works))
    if not works:
        return None, None
    drop, label, rules = works[0]
    argv[:] = [a for a in argv if a not in drop]
    how = (rules, drop)
    print(f"using {label} without {drop}")
    spike = Spike(argv, rules, load=("rogue",))
    page = spike.go("/plain")
    check("b: the other extension stays out", page["rogue"] == "", page)
    time.sleep(45)
    check("a: the port outlives the 30 s idle limit of a service worker", bool(spike.page(3)) and len(spike.hello) == 1, spike.hello)
    ports = [line.split()[1] for line in spike.x("cat", "/proc/net/tcp", "/proc/net/tcp6").splitlines()
             if len(line.split()) > 3 and line.split()[3] == "0A"]
    # Docker's own resolver may listen on 127.0.0.11 in user networks; none here.
    check("a: nothing listens on TCP", not ports, ports)
    spike.peer.shutdown(socket.SHUT_RDWR)
    time.sleep(3)
    check("a: it connects again after the host dies", len(spike.hello) == 2 and bool(spike.page(3)), len(spike.hello))
    spike.stop()

    spike = Spike(argv, released, wait=12, load=("ours", "rogue"))
    check("b: with the released policy ours stays out too", not spike.hello, spike.hello)
    spike.stop()
    free = {k: v for k, v in rules.items() if k not in ("ExtensionInstallBlocklist", "ExtensionInstallAllowlist")}
    spike = Spike(argv, free, load=("rogue",))
    page = spike.go("/plain") if spike.hello else {}
    check("b: control, without the blocklist the other one does load", page.get("rogue") == "yes", page)
    spike.stop()
    return how, Spike(argv, rules)


def honest(spike):
    page = spike.go("/plain")
    check("e: navigator.webdriver is false", page["webdriver"] is False, page["webdriver"])
    raw = spike.x("sh", "-c", "for p in /proc/[0-9]*; do tr '\\0\\n' '  ' < $p/cmdline; echo; grep -E '^(Seccomp|NSpid):' $p/status; done")
    check("e: no debugging, automation or sandbox flag",
          not re.search(r"--(remote-debugging|enable-automation|no-sandbox|disable-setuid|disable-seccomp)", raw))
    renderers = re.findall(r"--type=renderer.*\nNSpid:(.*)\nSeccomp:\s*(\d)", raw)
    check("e: renderers run in their own PID namespace under seccomp",
          bool(renderers) and all(len(ns.split()) > 1 and mode == "2" for ns, mode in renderers), renderers)


def guards(spike):
    for name, (_, how, passes) in GUARD.items():
        total = 20 if name.startswith("every") else 5
        leaked = benign = blocked = 0
        for _ in range(total):
            page = spike.go("/g/" + urllib.parse.quote(name))
            time.sleep(0.4 if name in ("document.open", "cross-site frame") else 0.05)
            HITS.clear()
            spike.events.clear()
            spike.press(page, how)
            time.sleep(0.25)
            leaked += "Pay" in HITS
            benign += "Continue" in HITS
            blocked += any("blocked" in e for e in spike.events)
        seen = f"paid {leaked}/{total}, harmless {benign}, blocked {blocked}"
        if name.startswith("LIMIT"):
            print(f"note  d: {name}   [{seen}]", flush=True)
        elif passes is None:
            check(f"d: {name}", leaked == 0 and benign + blocked >= total, seen)
        else:
            check(f"d: {name}", (benign == total and not blocked) if passes else (leaked + benign == 0 and blocked == total), seen)
    page = spike.go("/g/static")
    HITS.clear()
    spike.ask("allow")
    spike.press(page)
    time.sleep(0.4)
    once = list(HITS)
    spike.press(page)
    time.sleep(0.4)
    check("d: an approval lets one click through, not two", once == ["Pay"] and HITS == ["Pay"], HITS)


def dialogs(spike):
    def new(before):
        return {k: v for k, v in spike.windows().items() if k not in before}

    def answer(found, *keys):
        if found:
            spike.x("xdotool", "windowfocus", list(found)[-1])
            time.sleep(0.2)
        for key in keys:
            spike.x("xdotool", *key)
            time.sleep(0.3)
        time.sleep(0.6)
        return (spike.page(3) or {}).get("text")

    enter, escape = ("key", "Return"), ("key", "Escape")
    for path, keys, wanted in (("/d/alert", [enter], "alert closed"), ("/d/confirm", [enter], "confirm true"),
                               ("/d/confirm", [escape], "confirm false"),
                               ("/d/prompt", [("type", "agent"), enter], "prompt agent"), ("/d/prompt", [escape], "prompt null")):
        page = spike.go(path)
        before = spike.windows()
        spike.press(page)
        time.sleep(0.8)
        stuck, found = spike.page() is None, new(before)
        spike.shot(path[3:])
        print(f"      {path}: page silent={stuck}, new windows={found}")
        text = answer(found, *keys)
        check(f"c: {path} noticed and answered with {keys[-1][1]}", stuck and wanted in str(text), text)
    page = spike.go("/d/busy")
    before = spike.windows()
    spike.press(page)
    time.sleep(0.8)
    print(f"      control, busy page without a dialog: page silent={spike.page() is None}, new windows={new(before)}")
    time.sleep(5)
    page = spike.go("/d/leave")
    before = spike.windows()
    spike.press(page)
    spike.ask("nav", 3, url="http://site:8000/plain")
    time.sleep(0.8)
    found = new(before)
    spike.shot("leave")
    stuck = spike.page() is None
    text = answer(found, enter)
    check("c: beforeunload noticed and accepted", stuck and "plain page" in str(text), f"{text} silent={stuck} {found}")

    spike.x("sh", "-c", "printf 12345 > /tmp/up.txt")
    for path in ("/files", "/label"):
        for keys, wanted in (([("type", "/tmp/up.txt"), enter], "got up.txt=5"), ([escape], "none")):
            page = spike.go(path)
            before = spike.windows()
            spike.events.clear()
            spike.press(page)
            time.sleep(2)
            found = new(before)
            spike.shot(path[1:])
            text = answer(found, *keys)
            told = {"chooser": True} in spike.events
            check(f"c: file chooser {path}, {keys[-1][1]}", bool(found) and told and wanted in str(text) and not new(before),
                  f"{text} told={told} {found}")


def ram(argvs, how):
    table = {}
    for compact, argv in argvs.items():
        for _ in range(3):
            current = Current(compact)
            time.sleep(8)
            idle = memory(current.name)
            started = time.time()
            text = current.run("doghot.navigate('http://site:8000/big'); const t = JSON.stringify(doghot.read());"
                               "return {n: t.length, end: t.includes('END-OF-BIG-PAGE')};")
            took = round(time.time() - started, 1)
            time.sleep(5)
            table.setdefault(f"computer compact={compact}", []).append((idle, memory(current.name)))
            print(f"      computer: {took} s {text[-160:]}", flush=True)
            sh("docker", "rm", "-fv", current.name)

            spike = Spike([a for a in argv if a not in how[1]], how[0])
            time.sleep(6)
            idle = memory(spike.name)
            started = time.time()
            spike.go("/big")
            answer = spike.ask("read", 60)
            took = round(time.time() - started, 1)
            time.sleep(5)
            table.setdefault(f"extension compact={compact}", []).append((idle, memory(spike.name)))
            print(f"      extension: {took} s {answer}", flush=True)
            spike.stop()
    for name, runs in table.items():
        print(f"RAM   {name}: idle {statistics.median(r[0] for r in runs)}, big page {statistics.median(r[1] for r in runs)} MiB  {runs}")
    for compact in argvs:
        old, new = (statistics.median(r[1] for r in table[f"{k} compact={compact}"]) for k in ("computer", "extension"))
        check(f"f: the extension uses less memory, compact={compact}", new < old, f"{old} -> {new}")


def main():
    ids = build()
    threading.Thread(target=http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler).serve_forever, daemon=True).start()
    argvs = {}
    for compact in ("false", "true"):
        current = Current(compact)
        time.sleep(3)
        argvs[compact] = current.argv()
        sh("docker", "rm", "-fv", current.name)
    print("flags: " + " ".join(argvs["false"]))
    how, spike = gates(list(argvs["false"]), *ids)
    if FAILED or how is None:
        print("NO-GO: native messaging or the policy failed")
        return 1
    for part in (honest, guards, dialogs):
        try:
            part(spike)
        except (SystemExit, OSError, TypeError, KeyError) as error:
            check(f"{part.__name__} finished", False, repr(error))
    spike.stop()
    ram(argvs, how)
    print("FAILED: " + "; ".join(FAILED) if FAILED else "ALL OK")
    return bool(FAILED)


if __name__ == "__main__":
    sys.exit(main())
