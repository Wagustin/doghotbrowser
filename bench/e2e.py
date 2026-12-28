import base64
import functools
import http.client
import http.server
import json
import urllib.parse
import socket
import os
import pathlib
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
import traceback
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]
SITE = "http://127.0.0.1:8765"
# Served over HTTP: the browser policy blocks file: URLs.
PAGE_URL = SITE + "/page.html"
TEST_PASSWORD = "e2e-not-a-real-secret"
BASE = "http://127.0.0.1:7300"
AGENT_TOKEN = "wave8-agent-test-token-000000000000"
HUMAN_TOKEN = "wave8-human-test-token-000000000000"
PHASES = os.environ.get(
    "E2E_PHASES", "core,recovery,mcp,vnc,offscreen,vault,tabs,popup,frames,dialog,files,typing,guard,guard_domain,ssrf,persist,viewer").split(",")
UPLOAD_DIR = "/tmp/doghot-e2e-uploads"
DOWNLOAD_DIR = "/tmp/doghot-e2e-downloads"

ELEMENT_RE = re.compile(r'^#(\d+) (\S+) "((?:[^"\\]|\\.)*)" (-?\d+),(-?\d+),(-?\d+),(-?\d+)(.*)$')
VALUE_RE = re.compile(r' = "((?:[^"\\]|\\.)*)"\s*$')
TEXT_RE = re.compile(r'^txt (-?\d+),(-?\d+) (\S+) "((?:[^"\\]|\\.)*)"')
ESCAPES = {"n": "\n", '"': '"', "\\": "\\"}

result = {"checks": {}, "errors": {}, "pss_kb": {}, "service_log": "doghot.log"}
latency = {}


def unescape(text):
    return re.sub(r"\\(.)", lambda m: ESCAPES.get(m.group(1), m.group(0)), text)


def parse_view(text):
    elements, texts = [], []
    for line in text.splitlines():
        match = ELEMENT_RE.match(line)
        if match:
            rest = match.group(8)
            value = VALUE_RE.search(rest)
            elements.append({
                "id": int(match.group(1)), "role": match.group(2),
                "name": unescape(match.group(3)),
                "rect": [int(match.group(i)) for i in (4, 5, 6, 7)],
                "value": unescape(value.group(1)) if value else None,
            })
            continue
        match = TEXT_RE.match(line)
        if match:
            texts.append({"x": int(match.group(1)), "y": int(match.group(2)),
                          "role": match.group(3), "text": unescape(match.group(4))})
    return {"elements": elements, "texts": texts}


def find_element(view, role, name):
    return next((e for e in view["elements"]
                 if e["role"] == role and e["name"] == name), None)


def parse_events(view):
    blocks = [t for t in view["texts"] if t["role"] == "pre"] or \
        [t for t in view["texts"] if t["text"].lstrip().startswith("[")]
    if not blocks:
        return [], None
    raw = blocks[-1]["text"]
    try:
        return json.loads(raw), None
    except ValueError:
        return [], raw


def self_test():
    sample = "\n".join([
        '@view 1 t=0 screen=1280x800 state=active focus=#3 scroll=0,0/0',
        '#3 textbox "Mensaje" 100,200,300,40 = "hola ñandú"',
        '#4 button "Go" 100,300,50,30',
        '#5 textbox "Nota \\"corta\\"" 1,2,3,4 = "di \\"hola\\"\\nlinea \\\\ fin"',
        'txt 10,20 pre "[{\\"name\\":\\"mousemove\\",\\"trusted\\":true},'
        '{\\"name\\":\\"mousedown\\",\\"target\\":\\"message\\",\\"trusted\\":true}]"',
        'dlg none',
    ])
    view = parse_view(sample)
    assert find_element(view, "textbox", "Mensaje")["value"] == "hola ñandú"
    assert find_element(view, "button", "Go")["rect"] == [100, 300, 50, 30]
    nota = find_element(view, "textbox", 'Nota "corta"')
    assert nota["value"] == 'di "hola"\nlinea \\ fin', nota["value"]
    events, raw = parse_events(view)
    assert raw is None and [e["name"] for e in events] == ["mousemove", "mousedown"]
    assert events[1]["target"] == "message" and events[1]["trusted"] is True
    broken = parse_view('txt 1,1 pre "[{\\"name\\":"')
    assert parse_events(broken) == ([], '[{"name":')
    print("self-test ok")


def call(name, arguments=None, request_id=1):
    body = json.dumps({"jsonrpc": "2.0", "id": request_id, "method": "tools/call",
                       "params": {"name": name, "arguments": arguments or {}}}).encode()
    request = urllib.request.Request(BASE + "/mcp", data=body, headers={
        "Authorization": f"Bearer {AGENT_TOKEN}", "Content-Type": "application/json"})
    started = time.perf_counter()
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            reply = json.loads(response.read())
    except Exception as error:
        reply = {"error": {"message": f"transport: {error}"}}
    latency.setdefault(name, []).append(round((time.perf_counter() - started) * 1000, 1))
    return reply


def execute_code(code):
    body = json.dumps({"code": code}).encode()
    request = urllib.request.Request(BASE + "/execute", data=body, headers={
        "Authorization": f"Bearer {AGENT_TOKEN}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.loads(response.read())
    except urllib.error.HTTPError as error:
        return {"error": f"{error}: {error.read().decode(errors='replace')}"}
    except Exception as error:
        return {"error": str(error)}


def ok(reply):
    return "error" not in reply and not reply.get("result", {}).get("isError")


def text_of(reply):
    return reply.get("result", {}).get("content", [{}])[0].get("text", "")


def remember_failure(key, reply):
    if not ok(reply):
        result.setdefault(key, [])
        result[key] = (result[key] + [reply])[-5:]


def view_now():
    reply = call("view")
    remember_failure("view_failures", reply)
    raw = text_of(reply)
    return raw, parse_view(raw)


def wait_view(predicate, seconds):
    deadline = time.time() + seconds
    raw, view = view_now()
    while not predicate(view) and time.time() < deadline:
        time.sleep(1)
        raw, view = view_now()
    return raw, view


def has_textbox(view):
    return find_element(view, "textbox", "Mensaje") is not None


def ppid(pid):
    stat = pathlib.Path(f"/proc/{pid}/stat").read_text()
    return int(stat.rsplit(")", 1)[1].split()[1])


def descendants(root_pid):
    parents = {}
    for entry in pathlib.Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                parents[int(entry.name)] = ppid(entry.name)
            except (OSError, ValueError, IndexError):
                continue
    found = {root_pid}
    while True:
        more = {pid for pid, parent in parents.items() if parent in found} - found
        if not more:
            return found
        found |= more


def chrome_pids():
    listed = subprocess.run(["pgrep", "-f", "chrome|chromium"],
                            capture_output=True, text=True).stdout.split()
    pids = []
    for pid in listed:
        try:
            cmdline = pathlib.Path(f"/proc/{pid}/cmdline").read_bytes().decode(errors="ignore")
        except OSError:
            continue
        if "--user-data-dir=" in cmdline:
            pids.append(int(pid))
    return sorted(pids)


def pss_tree(server_pid):
    roots = [server_pid] + [int(pid) for pid in subprocess.run(
        ["pgrep", "-f", "Xvnc"], capture_output=True, text=True).stdout.split()]
    pids = set()
    for root_pid in roots:
        pids |= descendants(root_pid)
    measured = {}
    for pid in pids:
        try:
            for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    measured[pid] = int(line.split()[1])
                    break
        except (OSError, ValueError):
            pass
    return measured


def run_phase(name, function):
    try:
        function()
    except Exception:
        result["errors"][name] = traceback.format_exc()


def core():
    checks = result["checks"]
    navigate = call("navigate", {"url": PAGE_URL}, 1)
    result["navigate_response"] = navigate
    checks["mcp_navigate"] = ok(navigate)
    raw, view = wait_view(has_textbox, 10)
    checks["view"] = bool(raw)
    checks["view_has_textbox"] = has_textbox(view)

    # Keyboard focus follows the pointer and Chromium has no window manager to
    # activate it, so (as an agent would) click the field before typing.
    field = find_element(view, "textbox", "Mensaje")
    checks["click"] = False
    if field:
        checks["click"] = ok(call("click", {"target": f"#{field['id']}"}, 3))
    time.sleep(.5)
    raw, view = view_now()
    events, raw_events = parse_events(view)
    checks["click_hit_target"] = any(
        e.get("name") == "mousedown" and e.get("target") == "message" for e in events)

    typed = call("type", {"text": "hola ñandú", "wpm": 300}, 2)
    checks["type"] = ok(typed)
    time.sleep(.5)
    raw, view = view_now()
    field = find_element(view, "textbox", "Mensaje")
    events2, _ = parse_events(view)
    last_input = next((e for e in reversed(events2) if e.get("name") == "input"), {})
    checks["typed_text_visible"] = (
        (field is not None and field["value"] == "hola ñandú")
        or last_input.get("value") == "hola ñandú")
    events = events2 or events
    names = [e.get("name") for e in events]
    mousemove = names.index("mousemove") if "mousemove" in names else None
    mousedown = names.index("mousedown") if "mousedown" in names else None
    checks["trusted_mouse_order"] = (
        mousemove is not None and mousedown is not None and mousemove < mousedown
        and bool(events) and all(e.get("trusted") is True for e in events))

    checks["key"] = ok(call("key", {"combo": "Enter"}, 4))
    time.sleep(.5)
    raw, view = view_now()
    events, raw_events = parse_events(view)
    checks["key_enter_submit"] = any(e.get("name") == "submit" for e in events)
    result["page_text"] = raw
    result["events"] = events
    if raw_events is not None:
        result["events_raw"] = raw_events


def offscreen():
    checks = result["checks"]
    response = call("navigate", {"url": PAGE_URL}, 1)
    checks["offscreen_navigate"] = ok(response)
    reply = execute_code(
        'var target = doghot.find({role:"button",name:"Offscreen target",scope:"page"}); '
        'doghot.click(target.id);')
    checks["click_offscreen_autoscroll"] = bool(reply.get("ok"))
    if not reply.get("ok"):
        result["offscreen_reply"] = reply
        print("offscreen click:", reply)


def recovery():
    checks = result["checks"]
    result["pss_kb"] = {str(p): kb for p, kb in pss_tree(SERVER.pid).items()}
    result["pss_active_kb_total"] = sum(result["pss_kb"].values())
    before = set(chrome_pids())
    root = next((pid for pid in sorted(before) if ppid(pid) == SERVER.pid),
                min(before, default=None))
    checks["chromium_recovered"] = False
    if root:
        os.kill(root, 9)
        deadline = time.time() + 25
        while time.time() < deadline:
            if set(chrome_pids()) - before:
                checks["chromium_recovered"] = True
                break
            time.sleep(.5)
    time.sleep(2)
    checks["mcp_after_restart"] = False
    deadline = time.time() + 30
    while time.time() < deadline:
        navigate_reply = call("navigate", {"url": PAGE_URL}, 5)
        remember_failure("restart_navigate_failures", navigate_reply)
        if ok(navigate_reply):
            raw, view = view_now()
            if has_textbox(view):
                checks["mcp_after_restart"] = True
                break
        time.sleep(1)
    after = pss_tree(SERVER.pid)
    result["pss_after_restart_kb"] = {str(p): kb for p, kb in after.items()}
    result["pss_after_restart_kb_total"] = sum(after.values())


def mcp():
    completed = subprocess.run(
        [sys.executable, str(ROOT / "bench/mcp_client_check.py"), BASE + "/mcp"],
        capture_output=True, text=True, timeout=180)
    result["mcp_python_client"] = {
        "returncode": completed.returncode,
        "stdout": completed.stdout[-4000:], "stderr": completed.stderr[-4000:]}
    result["checks"]["mcp_python_client"] = completed.returncode == 0


def handshake(token=None, origin="http://127.0.0.1:7300"):
    connection = http.client.HTTPConnection("127.0.0.1", 7300, timeout=10)
    headers = {"Connection": "Upgrade", "Upgrade": "websocket",
               "Sec-WebSocket-Version": "13",
               "Sec-WebSocket-Key": base64.b64encode(os.urandom(16)).decode(),
               "Origin": origin}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    try:
        connection.request("GET", "/vnc", headers=headers)
        return connection.getresponse().status
    finally:
        connection.close()


def vnc():
    checks = result["checks"]
    checks["vnc_no_token_401"] = handshake() == 401
    checks["vnc_agent_403"] = handshake(AGENT_TOKEN) == 403
    checks["vnc_human_101"] = handshake(HUMAN_TOKEN) == 101
    checks["vnc_cross_origin_403"] = handshake(HUMAN_TOKEN, "https://evil.test") == 403
    with urllib.request.urlopen(BASE + "/", timeout=10) as response:
        body = response.read().decode(errors="ignore").lower()
        checks["viewer_page"] = response.status == 200 and "<html" in body


def run_js(code):
    reply = execute_code(code)
    result.setdefault("js", []).append(reply)
    return reply


def has_text(view, needle):
    return any(needle in t["text"] for t in view["texts"])


def vault():
    checks = result["checks"]
    checks["vault_navigate"] = ok(call("navigate", {"url": SITE + "/login.html"}))
    _, view = wait_view(lambda v: find_element(v, "textbox", "User") is not None, 10)
    user = find_element(view, "textbox", "User")
    password = find_element(view, "textbox", "Password")
    framed = find_element(view, "textbox", "Framed password")
    checks["vault_fields_visible"] = bool(user and password and framed)
    if not checks["vault_fields_visible"]:
        return
    fill = 'return doghot.secrets.fill("e2e", "%s", "#%d");'
    checks["vault_fill_user"] = bool(run_js(fill % ("username", user["id"])).get("ok"))
    checks["vault_fill_password"] = bool(run_js(fill % ("password", password["id"])).get("ok"))
    refused = json.dumps(run_js(fill % ("password", user["id"])))
    checks["vault_refuses_text_field"] = "only in a password field" in refused
    refused = json.dumps(run_js(fill % ("password", framed["id"])))
    checks["vault_refuses_frame"] = "inside a frame" in refused
    _, view = view_now()
    show = find_element(view, "button", "Show password")
    if show:
        call("click", {"target": f"#{show['id']}"})
    revealed = json.dumps(run_js("return doghot.viewJson({});"))
    checks["vault_revealed_password_redacted"] = (TEST_PASSWORD not in revealed
                                                  and "[stored secret hidden by doghot]" in revealed)
    _, view = view_now()
    button = find_element(view, "button", "Sign in")
    if button:
        call("click", {"target": f"#{button['id']}"})
    _, view = wait_view(lambda v: has_text(v, "LOGIN_"), 8)
    checks["vault_login_ok"] = has_text(view, "LOGIN_OK")
    below_the_fold()


def below_the_fold():
    checks = result["checks"]
    call("navigate", {"url": SITE + "/login-low.html"})
    reply = run_js('''
        var all = doghot.viewJson({scope: "page"}).elements;
        var id = function (name) {
            return "#" + all.filter(function (e) { return e.role === "textbox" && e.name === name; })[0].id;
        };
        doghot.secrets.fill("e2e", "username", id("Low user"));
        doghot.secrets.fill("e2e", "password", id("Low password"));
        doghot.scroll(-3000);
        doghot.wait(500);
        doghot.fill(id("Low note"), "reached");
        return JSON.stringify(doghot.viewJson({scope: "page"}).elements);
    ''')
    text = json.dumps(reply)
    checks["vault_fills_below_the_fold"] = bool(reply.get("ok")) and "reached" in text
    checks["vault_below_the_fold_hidden"] = TEST_PASSWORD not in text
    text = json.dumps(run_js("for (var i = 0; i < 33; i++) doghot.url(); return 1;"))
    checks["script_limit_says_what_ran"] = "earlier ones did" in text


def popup():
    checks = result["checks"]
    checks["popup_navigate"] = ok(call("navigate", {"url": SITE + "/popup.html"}))
    _, view = wait_view(lambda v: find_element(v, "button", "Open popup") is not None, 10)
    button = find_element(view, "button", "Open popup")
    checks["popup_button"] = button is not None
    if not button:
        return
    run_js('doghot.click(%d, {followTab: true}); return 1;' % button["id"])
    _, view = wait_view(lambda v: has_text(v, "opener"), 8)
    checks["popup_reaches_opener"] = has_text(view, "opener ok")
    call("navigate", {"url": SITE + "/popup-close.html"})
    _, view = wait_view(lambda v: find_element(v, "button", "Login popup") is not None, 10)
    button = find_element(view, "button", "Login popup")
    checks["popup_self_close"] = False
    if button:
        reply = run_js('doghot.click(%d, {followTab: true}); doghot.wait(3500); return doghot.read();'
                       % button["id"])
        checks["popup_self_close"] = "opener still here" in str(reply.get("result", ""))
    reply = run_js('doghot.click({name: "Verify popup"}, {followTab: true});'
                   ' doghot.click({name: "Confirm and close"}); return doghot.read();')
    checks["popup_click_closes"] = bool(reply.get("ok")) and "opener still here" in str(reply.get("result", ""))


def frames():
    checks = result["checks"]
    checks["frames_navigate"] = ok(call("navigate", {"url": SITE + "/frames.html"}))
    _, view = wait_view(lambda v: find_element(v, "button", "Inside frame") is not None, 10)
    button = find_element(view, "button", "Inside frame")
    checks["frame_button_visible"] = button is not None
    if button:
        call("click", {"target": f"#{button['id']}"})
        _, view = wait_view(lambda v: has_text(v, "CLICKED"), 8)
        checks["frame_button_clicked"] = has_text(view, "CLICKED")


def dialog():
    checks = result["checks"]
    checks["dialog_navigate"] = ok(call("navigate", {"url": SITE + "/dialog.html"}))
    _, view = wait_view(lambda v: find_element(v, "button", "Open confirm") is not None, 10)
    button = find_element(view, "button", "Open confirm")
    checks["dialog_button"] = button is not None
    if not button:
        return
    call("click", {"target": f"#{button['id']}"})
    warned = False
    deadline = time.time() + 20
    while time.time() < deadline:
        if "JavaScript dialog open" in text_of(call("view")):
            warned = True
            break
        time.sleep(.5)
    checks["view_warns_dialog"] = warned
    checks["dialog_accept"] = ok(call("dialog", {"accept": True}))
    _, view = wait_view(lambda v: has_text(v, "accepted"), 8)
    checks["dialog_accepted"] = has_text(view, "accepted")


def files():
    checks = result["checks"]
    checks["files_navigate"] = ok(call("navigate", {"url": SITE + "/files.html"}))
    _, view = wait_view(lambda v: find_element(v, "textbox", "Choose file") is not None, 10)
    picker = find_element(view, "textbox", "Choose file")
    checks["files_input_visible"] = picker is not None
    if not picker:
        return
    upload_path = os.path.join(UPLOAD_DIR, "upload-test.txt")
    with open(upload_path, "w") as handle:
        handle.write("doghot e2e upload\n")
    expected_size = os.path.getsize(upload_path)
    checks["files_upload"] = ok(
        call("upload", {"target": f"#{picker['id']}", "path": upload_path}))
    _, view = wait_view(lambda v: has_text(v, "upload-test.txt"), 8)
    checks["files_name_shown"] = has_text(view, "upload-test.txt")
    checks["files_size_shown"] = has_text(view, f"{expected_size} bytes")
    call("upload", {"target": "file:1", "path": upload_path})
    _, view = wait_view(lambda v: has_text(v, "hidden got"), 8)
    checks["files_hidden_input"] = has_text(view, "hidden got upload-test.txt")
    link = find_element(view, "link", "Download file")
    checks["files_download"] = False
    if link:
        call("click", {"target": f"#{link['id']}"})
        deadline = time.time() + 15
        listed = []
        while time.time() < deadline:
            try:
                listed = json.loads(text_of(call("downloads")))
            except ValueError:
                listed = []
            if any(entry["name"] == "files.html" for entry in listed):
                break
            time.sleep(1)
        checks["files_download"] = any(entry["name"] == "files.html" for entry in listed)


def human(path, body=None):
    request = urllib.request.Request(
        BASE + path, data=None if body is None else json.dumps(body).encode(),
        headers={"Authorization": f"Bearer {HUMAN_TOKEN}", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=10) as response:
        return json.loads(response.read() or b"null")


def guarded_click(decision, path="/guard.html", wait=0):
    """Clicks the guarded button, answers the approval and returns (entry, reply, view)."""
    call("navigate", {"url": SITE + path})
    _, view = wait_view(lambda v: find_element(v, "button", "Guarded action") is not None, 10)
    button = find_element(view, "button", "Guarded action")
    if not button:
        return None, {}, view
    reply = {}
    worker = threading.Thread(
        target=lambda: reply.update(call("click", {"target": f"#{button['id']}"})))
    worker.start()
    entry = None
    deadline = time.time() + 10
    while time.time() < deadline and entry is None:
        entry = next((item for item in human("/approvals")
                      if "Guarded action" in item["detail"]), None)
        time.sleep(.3)
    if entry:
        time.sleep(wait)
        human(decision, {"id": entry["id"]})
    worker.join(40)
    time.sleep(1)
    _, view = view_now()
    return entry, reply, view


def typing():
    """Every character arrives at the default speed, accents and symbols too."""
    checks = result["checks"]
    text = "Peru nandu Perú ñandú ¿qué tal? € 日本"
    call("navigate", {"url": PAGE_URL})
    _, view = wait_view(has_textbox, 10)
    call("click", {"target": f"#{find_element(view, 'textbox', 'Mensaje')['id']}"})
    started = time.time()
    call("type", {"text": text})
    result["type_ms_per_char"] = round((time.time() - started) * 1000 / len(text), 1)
    time.sleep(.5)
    _, view = view_now()
    checks["typing_all_characters"] = find_element(view, "textbox", "Mensaje")["value"] == text
    broken = call("navigate", {"url": "http://127.0.0.1:8799/"})
    checks["navigate_reports_failure"] = "ERR_CONNECTION_REFUSED" in json.dumps(broken)
    checks["navigate_hints_empty_page"] = "little content" in text_of(
        call("navigate", {"url": SITE + "/missing.html"}))


def guard():
    checks = result["checks"]
    entry, reply, view = guarded_click("/deny")
    checks["guard_pending_listed"] = entry is not None
    checks["guard_deny_blocks"] = ("rejected_by_human" in json.dumps(reply)
                                   and has_text(view, "not clicked"))
    _, _, view = guarded_click("/approve")
    checks["guard_approve_clicks"] = has_text(view, "clicked 1")
    _, reply, _ = guarded_click("/approve", "/guard.html?leave", wait=8)
    checks["guard_recheck_refuses"] = "page changed" in json.dumps(reply)
    guard_races()
    checks["guard_no_stale"] = human("/approvals") == []


def denied(tool, arguments):
    """Runs an action and denies what it asks; returns the request, the reply and the view."""
    reply = {}
    worker = threading.Thread(target=lambda: reply.update(call(tool, arguments)))
    worker.start()
    pending = []
    while worker.is_alive() and not pending:
        pending = human("/approvals")
        time.sleep(.2)
    for item in pending:
        human("/deny", {"id": item["id"]})
    worker.join(40)
    time.sleep(.5)
    return json.dumps(pending), json.dumps(reply), view_now()[1]


def guard_races():
    """The page changes after it was read, or when the mouse arrives."""
    checks = result["checks"]

    def race_page(mode, role="button", name="Continue"):
        call("navigate", {"url": f"{SITE}/guard-race.html?{mode}"})
        _, view = wait_view(lambda v: find_element(v, role, name) is not None, 10)
        return find_element(view, role, name)

    def expect(name, outcome, asks):
        asked, reply, view = outcome
        good = ("Guarded action" in asked and "rejected_by_human" in reply
                and has_text(view, "not clicked")) if asks else (
                    asked == "[]" and has_text(view, "clicked") and not has_text(view, "not clicked"))
        checks[f"guard_race_{name}"] = good
        if not good:
            result.setdefault("races", {})[name] = [asked, reply, view["texts"]]

    for mode, asks in (("late", True), ("hover", True), ("cover", True), ("scrolled", True),
                       ("none", False)):
        target = race_page(mode)
        call("key", {"combo": "x"})
        expect(mode, denied("click", {"target": f"#{target['id']}"}), asks)
    # A click on the text inside a button is a click on the button.
    x, y, w, h = race_page("late")["rect"]
    call("key", {"combo": "x"})
    expect("inner_text", denied("click", {"target": f"{x + w // 2},{y + h // 2}"}), True)
    for tool, arguments in (("key", {"combo": "space"}), ("key", {"combo": "Return"}),
                            ("type", {"text": "a b"})):
        race_page("late")
        call("key", {"combo": "Tab"})
        call("key", {"combo": "x"})
        expect(f"focused_{tool}_{list(arguments.values())[0]}", denied(tool, arguments), True)
    for mode, asks in (("form", True), ("elsewhere", False)):
        for tool, arguments in (("key", {"combo": "Return"}), ("type", {"text": "a b\n"})):
            field = race_page(mode, "textbox", "Amount")
            denied("click", {"target": f"#{field['id']}"})
            call("key", {"combo": "x"})
            expect(f"{mode}_{tool}", denied(tool, arguments), asks)

    # A tab inside the typed text moves the focus to the button.
    for name, field, text in (("tab_space", "Note", "x\t "), ("tab_return", "Memo", "a\t\n")):
        x, y, w, h = race_page("none", "textbox", field)["rect"]
        call("click", {"target": f"{x + w // 2},{y + h // 2}"})
        expect(name, denied("type", {"text": text}), True)

    target = race_page("twice")
    reply = json.dumps(call("click", {"target": f"#{target['id']}", "count": 2}))
    checks["guard_race_second_click"] = "clicked 1 of 2 times" in reply
    call("navigate", {"url": f"{SITE}/guard-race.html?frame"})
    time.sleep(2)
    view = view_now()[1]
    x, y, _, h = find_element(view, "textbox", "Amount")["rect"]
    reply = json.dumps(call("click", {"target": f"{x + 20},{y - 100}"}))
    checks["guard_race_foreign_frame"] = "cannot be checked" in reply
    if not checks["guard_race_foreign_frame"]:
        result.setdefault("races", {})["frame"] = reply


def start_server(extra=None):
    return subprocess.Popen(["target/debug/doghot", "serve", "--config", str(CONFIG)],
                            env=dict(SERVER_ENV, **(extra or {})), stdout=LOG,
                            stderr=subprocess.STDOUT)


def status():
    with urllib.request.urlopen(BASE + "/status", timeout=10) as response:
        return json.loads(response.read())


def restart(extra):
    global SERVER
    SERVER.terminate()
    SERVER.wait(timeout=20)
    subprocess.run(["pkill", "-f", "Xvnc :99"])
    time.sleep(1)
    SERVER = start_server(extra)
    return wait_healthz()


def guard_domain():
    """On a guarded site, keyboard and drag activations also wait for a person."""
    checks = result["checks"]
    checks["guard_domain_restart"] = restart({"DOGHOT_GUARD_DOMAINS": "127.0.0.1"})
    for kind in ("space", "drag"):
        call("navigate", {"url": SITE + "/guard.html"})
        _, view = wait_view(lambda v: find_element(v, "button", "Guarded action") is not None, 10)
        button = find_element(view, "button", "Guarded action")
        if kind == "space":
            call("key", {"combo": "Tab"})
            action = ("key", {"combo": "space"})
        else:
            action = ("drag", {"from": f"#{button['id']}", "to": f"#{button['id']}"})
        _, reply, view = denied(*action)
        checks[f"guard_domain_{kind}"] = ("rejected_by_human" in reply
                                          and has_text(view, "not clicked"))


def ssrf():
    """A page that moves itself to a blocked host is closed, not read."""
    checks = result["checks"]
    checks["ssrf_restart"] = restart({"DOGHOT_BLOCK_DOMAINS": "localhost"})
    target = SITE.replace("127.0.0.1", "localhost") + "/page.html"
    first = call("navigate", {"url": f"data:text/html,<script>setTimeout(()=>location='{target}',500)</script>"})
    time.sleep(3)
    second = call("view")
    seen = json.dumps([first, second])
    checks["ssrf_blocked"] = "went there by itself" in seen
    checks["ssrf_content_withheld"] = "Mensaje" not in seen
    request = urllib.request.Request(BASE + "/status", headers={"Host": "evil.test"})
    try:
        urllib.request.urlopen(request, timeout=10)
        checks["host_header_refused"] = False
    except urllib.error.HTTPError as error:
        checks["host_header_refused"] = error.code == 421


def jar_is_intact():
    call("navigate", {"url": SITE + "/cookie.html"})
    wanted = "jar: doghot_persist=yes,doghot_session=yes ls=yes"
    _, view = wait_view(lambda v: has_text(v, wanted), 10)
    return has_text(view, wanted)


def asleep():
    """Hibernation is reported first; Chromium takes a moment to quit cleanly."""
    deadline = time.time() + 40
    while time.time() < deadline:
        if status().get("rest", {}).get("hibernated") and not chrome_pids():
            return True
        time.sleep(1)
    return False


def persist():
    """Cookies and storage must survive a restart and a hibernation. Runs last."""
    global SERVER
    checks = result["checks"]
    call("navigate", {"url": SITE + "/cookie.html#set"})
    time.sleep(1)
    checks["persist_set"] = jar_is_intact()
    SERVER.send_signal(signal.SIGTERM)
    code = SERVER.wait(timeout=20)
    preferences = pathlib.Path("/tmp/doghot-e2e-profile/Default/Preferences")
    exit_type = json.loads(preferences.read_text()).get("profile", {}).get("exit_type")
    result["persist_exit_type"] = exit_type
    checks["persist_clean_exit"] = (
        code == 0 and exit_type == "Normal" and not chrome_pids()
        and "sending SIGTERM" not in pathlib.Path("doghot.log").read_text(errors="ignore"))
    # The test runs without a container, so nothing else reaps the old X server.
    subprocess.run(["pkill", "-f", "Xvnc :99"])
    time.sleep(1)
    SERVER = start_server({"DOGHOT_REST_LIGHT_AFTER": "3s", "DOGHOT_REST_DEEP_AFTER": "8s"})
    checks["persist_after_restart"] = wait_healthz() and jar_is_intact()
    checks["persist_hibernated"] = asleep()
    checks["persist_after_wake"] = jar_is_intact()
    # Set right before sleeping: Chromium only writes cookies every 30 seconds.
    call("navigate", {"url": SITE + "/cookie.html#late"})
    checks["persist_hibernated_again"] = asleep()
    call("navigate", {"url": SITE + "/cookie.html"})
    _, view = wait_view(lambda v: has_text(v, "doghot_late=yes"), 10)
    checks["persist_late_cookie"] = has_text(view, "doghot_late=yes")


def tabs():
    """Tabs stay open with their forms, up to a maximum, and survive a rest."""
    checks = result["checks"]
    reply = run_js('''
        doghot.reset();
        doghot.navigate("%s/login-low.html?n=0");
        var note = doghot.viewJson({scope: "page"}).elements.filter(function (e) {
            return e.name === "Low note"; })[0];
        doghot.fill("#" + note.id, "half-written");
        for (var i = 1; i < 6; i++) doghot.tabs.new("%s/login-low.html?n=" + i);
        return doghot.try(function () { return doghot.tabs.new("%s/login-low.html?n=6"); });
    ''' % (SITE, SITE, SITE))
    checks["tabs_seventh_refused"] = "max 6" in json.dumps(reply)
    reply = json.dumps(run_js('''
        var all = doghot.tabs.list().targetInfos.filter(function (t) { return t.type === "page"; });
        var first = all.filter(function (t) { return /n=0/.test(t.url); })[0];
        doghot.tabs.activate(first.targetId);
        var note = doghot.viewJson({scope: "page"}).elements.filter(function (e) {
            return e.name === "Low note"; })[0];
        return "open=" + all.length + " note=" + note.value;
    '''))
    checks["tabs_all_open"] = "open=6" in reply
    checks["tabs_form_kept"] = "note=half-written" in reply
    reply = json.dumps(run_js('''
        var pages = doghot.tabs.list().targetInfos.filter(function (t) { return t.type === "page"; });
        doghot.tabs.activate(pages[2].targetId);
        doghot.tabs.close(pages[2].targetId);
        var note = doghot.viewJson({scope: "page"}).elements.filter(function (e) {
            return e.name === "Low note"; })[0];
        doghot.fill("#" + note.id, "after-close");
        return doghot.viewJson({scope: "page"}).elements.map(function (e) { return e.value; }).join(" ");
    '''))
    checks["tabs_close_keeps_pointer_and_page"] = "after-close" in reply
    run_js("return doghot.reset();")
    checks["tabs_restart"] = restart({"DOGHOT_REST_LIGHT_AFTER": "3s", "DOGHOT_REST_DEEP_AFTER": "8s"})
    run_js('''
        for (var i = 1; i < 4; i++) doghot.tabs.new("%s/login-low.html?w=" + i);
        doghot.tabs.new("%s/page.html?last");
        return 1;
    ''' % (SITE, SITE))
    checks["tabs_hibernated"] = asleep()
    reply = json.dumps(run_js('''
        return doghot.url() + " | " + doghot.tabs.list().targetInfos.map(function (t) { return t.url; }).join(" ");
    '''))
    checks["tabs_back_on_the_same_one"] = reply.split("|")[0].count("page.html?last") == 1
    checks["tabs_restored"] = all("w=%d" % i in reply for i in range(1, 4))
    checks["tabs_reset"] = restart({}) and bool(run_js("return doghot.reset();").get("ok"))


def viewer():
    """The published listener: nothing but the viewer, and only while asked for."""
    checks = result["checks"]
    checks["viewer_restart"] = restart({
        "DOGHOT_VIEWER_ADDR": "127.0.0.1:7310", "DOGHOT_VIEWER_URL": "http://127.0.0.1:7310"})
    origin = {"Origin": "http://127.0.0.1:7310"}

    def ask(method, path, body=None, headers=None):
        connection = http.client.HTTPConnection("127.0.0.1", 7310, timeout=20)
        connection.request(method, path, body=body, headers=headers or {})
        response = connection.getresponse()
        data = response.read().decode(errors="replace")
        connection.close()
        return response.status, dict((k.lower(), v) for k, v in response.getheaders()), data

    def login(code):
        form = urllib.parse.urlencode({"code": code})
        return ask("POST", "/viewer/login", form, dict(
            origin, **{"Content-Type": "application/x-www-form-urlencoded"}))

    def refused(code, why):
        return login(code)[1].get("location") == f"/?login={why}"

    def new_code():
        asked = run_js('return doghot.handoff("captcha");')
        found = re.search(r"[A-Z2-9]{4}-[A-Z2-9]{4}", str(asked.get("result", "")))
        return found.group(0) if found else ""

    private = ["/mcp", "/execute", "/query", "/reset"]
    checks["viewer_no_agent_api"] = all(ask("POST", p, "{}", origin)[0] in (404, 405) for p in private) \
        and all(ask("GET", p)[0] == 404 for p in ["/catalog", "/audit", "/status", "/healthz", "/approvals"])
    checks["viewer_refuses_human_token"] = ask(
        "POST", "/control", "", dict(origin, Authorization=f"Bearer {HUMAN_TOKEN}"))[0] == 401
    checks["viewer_foreign_host"] = ask("GET", "/", headers={"Host": "evil.test"})[0] == 421
    checks["viewer_closed_first"] = refused("AAAA-AAAA", "closed")
    code = new_code()
    checks["viewer_handoff_code"] = bool(code)
    for _ in range(5):
        login("0000-0000")
    checks["viewer_guessing_closes"] = refused(code, "closed")
    # A real browser fills and submits the form, so its own Origin header is checked.
    code = new_code()
    call("navigate", {"url": "http://127.0.0.1:7310/"})
    _, view = wait_view(lambda v: find_element(v, "button", "Sign in") is not None, 10)
    field = find_element(view, "textbox", "Code")
    checks["viewer_browser_form"] = field is not None
    if field:
        call("click", {"target": f"#{field['id']}"})
        call("type", {"text": code})
        call("key", {"combo": "Return"})
    # Signed in, the page takes control, so the agent has to wait for the person.
    deadline = time.time() + 15
    checks["viewer_browser_login"] = False
    while time.time() < deadline and not checks["viewer_browser_login"]:
        time.sleep(1)
        checks["viewer_browser_login"] = "human_in_control" in json.dumps(call("view"))
    human("/release", {})
    checks["viewer_code_works_once"] = refused(code, "closed")
    call("navigate", {"url": SITE + "/page.html"})
    code = new_code()
    status_code, headers, _ = login(code)
    cookie = headers.get("set-cookie", "").split(";")[0]
    checks["viewer_login"] = status_code == 303 and cookie.startswith("doghot_viewer=")
    mine = dict(origin, Cookie=cookie)
    checks["viewer_watch"] = ask("POST", "/watch", "", mine)[0] == 200
    stream = socket.create_connection(("127.0.0.1", 7310), timeout=10)
    stream.sendall((
        "GET /vnc HTTP/1.1\r\nHost: 127.0.0.1:7310\r\nOrigin: http://127.0.0.1:7310\r\n"
        f"Cookie: {cookie}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
        "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: ZTJlZTJlZTJlZTJlZTJlZQ==\r\n\r\n").encode())
    checks["viewer_screen"] = b" 101 " in stream.recv(4096)
    checks["viewer_control"] = ask("POST", "/control", "", mine)[0] == 200
    checks["viewer_agent_waits"] = "human_in_control" in json.dumps(call("view"))
    checks["viewer_done"] = ask("POST", "/viewer/done", "", mine)[0] == 200
    stream.settimeout(3)
    try:
        while stream.recv(65536):
            pass
        checks["viewer_screen_cut"] = True
    except OSError:
        checks["viewer_screen_cut"] = False
    stream.close()
    checks["viewer_session_over"] = ask("POST", "/watch", "", mine)[0] == 401
    checks["viewer_closed_after"] = refused(code, "closed")
    checks["viewer_agent_resumes"] = "human_in_control" not in json.dumps(call("view"))


def serve_site():
    handler = functools.partial(QuietHandler, directory=str(ROOT / "tests/e2e"))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 8765), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def percentile(values, fraction):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(round(fraction * (len(ordered) - 1))))]


def wait_healthz():
    deadline = time.time() + 45
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(BASE + "/healthz") as response:
                return response.status == 200
        except Exception:
            time.sleep(.5)
    return False


def write_summary():
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    lines = ["| check | result |", "| --- | --- |"]
    lines += [f"| `{k}` | {'PASS' if v else 'FAIL'} |" for k, v in result["checks"].items()]
    if result["errors"]:
        lines += ["", "Script errors: " + ", ".join(result["errors"])]
    with open(path, "a") as summary:
        summary.write("\n".join(lines) + "\n")


def main():
    global SERVER, SERVER_ENV, LOG, CONFIG
    profile = pathlib.Path("/tmp/doghot-e2e-profile")
    state = pathlib.Path("/tmp/doghot-e2e-state")
    config = pathlib.Path("/tmp/doghot-e2e.toml")
    config.write_text(
        f'profile = "{profile}"\nstate_dir = "{state}"\n'
        f'chromium = "{os.environ.get("CHROME_BIN", "google-chrome-stable")}"\n'
        'display = ":99"\nsocket = "/tmp/doghot-e2e.sock"\n'
        'listen = "127.0.0.1:7300"\n')
    vault_file = pathlib.Path("/tmp/doghot-e2e-vault.json")
    vault_file.write_text(json.dumps({"credentials": [{
        "id": "e2e", "origins": [SITE], "username": "tester", "password": TEST_PASSWORD}]}))
    vault_file.chmod(0o600)
    shutil.rmtree(DOWNLOAD_DIR, ignore_errors=True)
    os.makedirs(UPLOAD_DIR, exist_ok=True)
    os.makedirs(DOWNLOAD_DIR, exist_ok=True)
    CONFIG = config
    SERVER_ENV = dict(os.environ, DOGHOT_AGENT_TOKEN=AGENT_TOKEN, DOGHOT_HUMAN_TOKEN=HUMAN_TOKEN, DOGHOT_ALLOW_LOCAL="1",
               DOGHOT_VAULT_FILE=str(vault_file), DOGHOT_UPLOAD_DIR=UPLOAD_DIR,
               DOGHOT_DOWNLOAD_DIR=DOWNLOAD_DIR,
               # The phases drive one tool per action; Code Mode hides those.
               DOGHOT_MODE="classic",
               # Only the guard page uses this label.
               DOGHOT_GUARD_ACTIONS="guarded action", DOGHOT_APPROVAL_TTL_SECS="20")
    serve_site()
    LOG = open("doghot.log", "w")
    SERVER = start_server()
    try:
        result["checks"]["healthz"] = wait_healthz()
        if result["checks"]["healthz"]:
            phases = {"core": core, "recovery": recovery, "mcp": mcp, "vnc": vnc, "offscreen": offscreen,
                      "vault": vault, "popup": popup, "frames": frames, "dialog": dialog, "files": files,
                      "typing": typing, "tabs": tabs, "guard": guard, "guard_domain": guard_domain, "viewer": viewer,
                      "ssrf": ssrf, "persist": persist}
            for name in PHASES:
                if name in phases:
                    run_phase(name, phases[name])
        else:
            result["errors"]["healthz"] = "doghot /healthz did not become ready"
    finally:
        SERVER.terminate()
        SERVER.wait(timeout=10)
        LOG.close()
        result["latency_ms"] = {
            tool: {"samples": samples, "p50": percentile(samples, .5),
                   "p95": percentile(samples, .95)}
            for tool, samples in latency.items()}
        pathlib.Path("bench-out.json").write_text(json.dumps(result, indent=2) + "\n")
        write_summary()
    failed = [k for k, v in result["checks"].items() if not v]
    print("failed checks:", failed or "none", "| script errors:", list(result["errors"]) or "none")
    sys.exit(0 if not failed and not result["errors"] else 1)


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        self_test()
        sys.exit(0)
    main()
