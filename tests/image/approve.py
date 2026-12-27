#!/usr/bin/env python3
"""Approvals with a remote viewer configured: the click does not wait, and is
done once, on the repeat, only if nothing changed. The page counts real clicks.
Takes the image as argument."""
import concurrent.futures
import http.server
import json
import re
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAME, PORT = "doghot-approve", 7600
AGENT = "approve-test-agent-token-000000000"
HUMAN = "approve-test-human-token-000000000"
PIN = "owner-pin-4821"
SECRET = "s3cret-Pass-9"
HITS = Counter()
FAILED = []
PAGE = """<!doctype html><html lang=en><title>Shop</title>
<button id=a onclick="hit('a')">Pay</button> <button onclick="hit('b')">Pay</button>
<p><button onclick="a.textContent='Pay everything'">Rename</button>
<button onclick="location.hash='other'">Jump</button> <button onclick="hit('plus')">Plus</button></p>
<input aria-label=Amount value=10>
<script>function hit(n){fetch('/hit/'+n)}
if(location.hash=='#leaves')setTimeout(()=>location.reload(),12000)</script>"""


ROW = """<p style="height:30px;margin:0"><button onclick="hit('row')">Pay</button></p>"""
PAGES = {
    "/shop": PAGE,
    # Buttons that change the list so that another row takes the first one's box.
    "/rows": """<!doctype html><title>Rows</title><button onclick="list.firstElementChild.remove()">Shift</button>
<div id=list>""" + ROW * 4 + """</div><script>function hit(n){fetch('/hit/'+n)}
if(location.hash=='#shift')setTimeout(()=>list.firstElementChild.remove(),8000);
if(location.hash=='#insert')setTimeout(()=>list.prepend(list.firstElementChild.cloneNode(true)),8000);</script>""",
    "/gone": """<!doctype html><title>Gone</title><div>""" + ROW.replace("'row')", "'gone');this.parentNode.remove()") * 3
             + """</div><script>function hit(n){fetch('/hit/'+n)}</script>""",
    "/drag": """<!doctype html><title>Drag</title><p><button onmousedown="hit('drag')">Pay token</button></p>
<p><button id=dest>Cart</button></p>
<script>function hit(n){fetch('/hit/'+n)}
setTimeout(()=>dest.replaceWith(dest.cloneNode(true)),8000);</script>""",
    "/grow": """<!doctype html><title>Grow</title><style>button:hover{transform:translateY(-3px) scale(1.15)}</style>
<p><button onclick="fetch('/hit/grow')">Pay</button></p>""",
    "/edge": """<!doctype html><title>Edge</title><p style="height:3000px">long</p>
<button style="position:fixed;bottom:0;left:0;width:100%;height:40px" onclick="fetch('/hit/edge')">Pay</button>""",
    "/popup": """<!doctype html><title>Popups</title>
<button onclick="open('http://other:8000/hit/elsewhere','a','width=300,height=200')">Elsewhere</button>
<button onclick="open('http://framed:8000/hit/door','b','width=300,height=200')">Door</button>""",
    "/frame": """<!doctype html><title>Frame</title><iframe src="http://other:8000/inner" width=300 height=120></iframe>
<button onmousedown="fetch('/hit/dragframe')">Grab</button>""",
    # Enter in either field would press "Pay now".
    "/keys": """<!doctype html><title>Keys</title>
<form onsubmit="fetch('/hit/sent/'+encodeURIComponent(who.value));return false">
<input id=who aria-label=Who> <input id=amount aria-label=Amount value=10> <button id=go>Pay now</button></form>
<script>const then=(h,f)=>location.hash==h&&setTimeout(f,9000);
then('#rename',()=>go.textContent='Pay everything');
then('#edit',()=>who.value='Mallory');
then('#focus',()=>amount.focus());</script>""",
    "/login": """<!doctype html><title>Login</title><input aria-label=User>
<input type=password aria-label=Password oninput="fetch('/hit/pw/'+this.value)">
<input type=password aria-label=Other oninput="fetch('/hit/other/'+this.value)">""",
    # A line break in the box only types; on the button, which has no name, it sends.
    "/notes": """<!doctype html><title>Notes</title>
<form onsubmit="fetch('/hit/noted');return false"><textarea aria-label=Note></textarea><button></button></form>""",
    "/tall": """<!doctype html><title>Tall</title>
<form onsubmit="return false"><textarea aria-label=Note style="height:3000px;width:600px"></textarea><button>Pay</button></form>""",
    "/total": """<!doctype html><title>Total</title><p onmouseover="sum.textContent='9999'" style="position:fixed;bottom:0;left:0;width:100%;height:200px">Details</p>
<p>Total <span id=sum>10</span></p><button onclick="fetch('/hit/total')">Pay now</button>""",
    "/drop": """<!doctype html><title>Drop</title><p><button>Card A</button></p>
<p><button id=zone onmouseup="fetch('/hit/dropped')">Delete zone, pay</button></p>""",
    "/confirm": """<!doctype html><title>Ask</title>
<button onclick="if(confirm('Pay 500 EUR?'))fetch('/hit/confirmed')">Continue</button>""",
    "/chat": """<!doctype html><title>Chat</title><textarea aria-label=Message></textarea>
<button onclick="fetch('/hit/chat')">Pay and send</button>
<script>document.querySelector('textarea').onkeydown=e=>{if(e.key=='Enter'){e.preventDefault();fetch('/hit/chat')}}</script>""",
    "/access": """<!doctype html><title>Access</title><button accesskey=p onclick="fetch('/hit/access')">Pay now</button>""",
    "/label": """<!doctype html><title>Label</title><label for=go style="position:fixed;top:0;left:0;width:100%;height:60%">Next step</label>
<p style="position:fixed;bottom:0"><button id=go onclick="fetch('/hit/label')">Pay now</button></p>""",
    "/jump": """<!doctype html><title>Jump</title><input aria-label=Code oninput="if(value.length==4)go.focus()">
<button id=go onclick="fetch('/hit/jumped')">Pay</button>""",
    "/plain": """<!doctype html><input aria-label=Say><button>Pay now</button>
<script>document.querySelector('input').onkeydown=e=>{if(e.key=='Enter')fetch('/hit/plain')}</script>""",
    "/rich": """<!doctype html><div contenteditable aria-label=Say style="height:60px;border:1px solid"></div><button>Pay now</button>
<script>document.querySelector('div').onkeydown=e=>{if(e.key=='Enter'){e.preventDefault();fetch('/hit/rich')}}</script>""",
    "/scripted": """<!doctype html><form onsubmit="return false"><textarea aria-label=Say></textarea><button type=button>Pay now</button></form>
<script>document.querySelector('textarea').onkeydown=e=>{if(e.key=='Enter'){e.preventDefault();fetch('/hit/scripted')}}</script>""",
    "/alias": """<!doctype html><button aria-label=Continue accesskey=q onclick="fetch('/hit/alias')">Pay now</button>""",
    "/finder": """<!doctype html><meta charset=utf-8><title>Finder</title><div role=search style="width:600px;height:200px">
<form onsubmit="fetch('/hit/searched');return false"><textarea aria-label=Buscar onkeydown="if(event.key=='Enter'){event.preventDefault();this.form.requestSubmit()}"></textarea><button type=button>Delete</button>
<input type=submit value=Search></form><p>Delete this suggestion</p></div>""",
    "/inner": """<!doctype html><button style="width:200px;height:60px" onclick="fetch('/hit/framed')">Go</button>""",
}


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/hit/"):
            HITS[self.path[5:]] += 1
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(PAGES.get(self.path, "").encode())

    def log_message(self, *_):
        pass


def docker(*args):
    return subprocess.run(["docker", *args], check=True, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout


def request(path, body=None, token=HUMAN, port=PORT):
    data = None if body is None else json.dumps(body).encode()
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data, headers)
    with urllib.request.urlopen(req, timeout=70) as reply:
        return reply.read().decode()


def script(code, port=PORT):
    return request("/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                            "params": {"name": "execute", "arguments": {"code": code}}},
                   AGENT, port)


def pending(port=PORT):
    return json.loads(request("/approvals", port=port))


def answer(path="/approve", port=PORT):
    asked = pending(port)
    check("one question is waiting", len(asked) == 1, asked)
    if asked:
        request(path, {"id": asked[0]["id"]}, port=port)


def check(what, ok, seen=""):
    print(("ok    " if ok else "FAIL  ") + what + ("" if ok else "\n      " + str(seen)[:2000]),
          flush=True)
    if not ok:
        FAILED.append(what)


def clicks():
    time.sleep(1)
    return sum(HITS.values())


def pay(n=0, options=""):
    return ("const all = doghot.findAll({role: 'button'}).filter(e => e.name.startsWith('Pay'));"
            f"return doghot.click('#' + all[{n}].id{options});")


def open_page(port=PORT, address="site:8000/shop"):
    script(f"return doghot.navigate('http://{address}');", port)


def held(what, seen, before):
    check(what, "approval_needed" in seen and clicks() == before, seen)


def start(name, port, *extra):
    docker("run", "-d", "--name", name, "--shm-size=512m", "--cap-drop", "ALL",
           "--security-opt", "no-new-privileges",
           "--security-opt", f"seccomp={ROOT}/docker/seccomp-doghot.json",
           "--add-host", "site:host-gateway", "--add-host", "framed:host-gateway",
           "--add-host", "other:host-gateway", "-p", f"127.0.0.1:{port}:7300",
           "-e", f"DOGHOT_TOKEN_AGENT={AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={HUMAN}",
           "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site,framed,other", "-e", "DOGHOT_GUARD_ACTIONS=pay",
           *extra, sys.argv[1])
    for _ in range(80):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=2) as reply:
                if reply.status == 200:
                    return
        except OSError:
            pass
        time.sleep(0.5)
    raise SystemExit("the container is not healthy")


def where(name):
    """The point of the first button of that name, as a script expression."""
    return (f"const e = doghot.find({{role: 'button', name: '{name}'}});"
            "const at = (e.x + 5) + ',' + (e.y + 5);")


def point(name):
    seen = script(where(name) + "return 'AT ' + at + ' END';")
    return seen.split("AT ")[1].split(" END")[0]


def rows():
    """Another element takes the place of the one a person approved."""
    for change in ("shift", "insert"):
        script("return doghot.navigate('about:blank');")
        open_page(address="site:8000/rows#" + change)
        loaded = time.monotonic()
        at = point("Pay")
        before = clicks()
        held(f"a row asks ({change})", script(f"return doghot.click('{at}');"), before)
        answer()
        time.sleep(max(0, loaded + 9 - time.monotonic()))
        held(f"another row in the same place is another question ({change})",
             script(f"return doghot.click('{at}');"), before)

    open_page(address="site:8000/gone")
    twice = "return doghot.click({role: 'button', name: 'Pay', nth: 0}, {count: 2});"
    before = clicks()
    held("a double click asks", script(twice), before)
    answer()
    seen = script(twice)
    check("a double click stops when the row under it is replaced",
          "clicked 1 of 2" in seen and clicks() == before + 1, (seen, HITS))

    open_page(address="site:8000/drag")
    loaded = time.monotonic()
    ends = point("Pay token"), point("Cart")
    drag = f"return doghot.drag('{ends[0]}', '{ends[1]}');"
    before = clicks()
    held("a drag asks", script(drag), before)
    answer()
    time.sleep(max(0, loaded + 9 - time.monotonic()))
    held("another element where the drag ends is another question", script(drag), before)
    answer()
    seen = script(drag)
    check("an approved drag is done", clicks() == before + 1, (seen, HITS))

    open_page(address="site:8000/grow")
    grow = "return doghot.click({role: 'button', name: 'Pay'});"
    before = clicks()
    held("a button that moves under the mouse asks", script(grow), before)
    answer()
    seen = script(grow)
    check("and one approval is enough for it", clicks() == before + 1, (seen, HITS))


def edge():
    open_page(address="site:8000/edge")
    pay_it = "return doghot.click({role: 'button', name: 'Pay'});"
    before = clicks()
    held("a button on the edge asks", script(pay_it), before)
    answer()
    seen = script(pay_it)
    check("and can be approved", clicks() == before + 1, (seen, HITS))


KEYS = PORT + 4
SEEN = []


def run(code):
    """A script in the keys container, keeping what the agent got to read."""
    SEEN.append(script(code, KEYS))
    return SEEN[-1]


def vault():
    """Two credentials for the page, one of them asking before every fill."""
    entry = {"origins": ["http://site:8000"], "password": SECRET}
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as file:
        json.dump({"credentials": [dict(entry, id="shop", require_approval=True),
                                   dict(entry, id="bank", require_approval=True),
                                   dict(entry, id="free")]}, file)
    Path(file.name).chmod(0o644)
    return ["-v", f"{file.name}:/vault.json:ro", "-e", "DOGHOT_VAULT_FILE=/vault.json"]


def sent():
    time.sleep(1)
    return {key: n for key, n in HITS.items() if key.startswith("sent/")}


def form(fragment=""):
    """The form, freshly loaded, with the keyboard in its first field."""
    for key in [k for k in HITS if k.startswith("sent/")]:
        del HITS[key]
    run("return doghot.navigate('about:blank');")
    run(f"return doghot.navigate('http://site:8000/keys{fragment}');")
    loaded = time.monotonic()
    run("return doghot.click({role: 'textbox', name: 'Who'});")
    return loaded


def asks(what, code):
    before = sent()
    seen = run(code)
    check(what, "approval_needed" in seen and sent() == before, (seen, before, sent()))
    return seen


ENTER = "return doghot.key('Return');"


def approve_enter(fragment=""):
    loaded = form(fragment)
    asks("Enter asks", ENTER)
    answer(port=KEYS)
    return loaded


def keys():
    start(NAME + "-keys", KEYS, "-e", "DOGHOT_VIEWER_URL=http://127.0.0.1:7999",
          "-e", f"DOGHOT_VIEWER_PIN={PIN}", *vault())

    form()
    asks("Enter that would pay asks", ENTER)
    detail = pending(KEYS)[0]["detail"]
    check("the question says the key and the button",
          detail.startswith("Press Return on") and "Pay now" in detail, detail)
    ids = [a["id"] for a in pending(KEYS)]
    asks("repeating Enter unanswered presses nothing", ENTER)
    check("and is the same question", [a["id"] for a in pending(KEYS)] == ids, pending(KEYS))
    answer(port=KEYS)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        both = list(pool.map(run, [ENTER, ENTER]))
    check("two repeats press once", sum(sent().values()) == 1, (both, sent()))

    form()
    asks("Enter asks again", ENTER)
    answer("/deny", KEYS)
    seen = run(ENTER)
    check("a rejected key is not pressed", "rejected_by_human" in seen and not sent(), seen)

    approve_enter()
    run("return doghot.click({role: 'textbox', name: 'Amount'});")
    asks("Enter in another field is another question", ENTER)

    approve_enter()
    run("return doghot.fill({role: 'textbox', name: 'Amount'}, '10000');")
    run("return doghot.click({role: 'textbox', name: 'Who'});")
    asks("a field edited after the approval voids it", ENTER)

    approve_enter()
    run("return doghot.navigate('http://site:8000/keys');")
    run("return doghot.click({role: 'textbox', name: 'Who'});")
    asks("a reload voids the key approval", ENTER)

    for fragment, what in (("#rename", "a renamed submit button"),
                           ("#edit", "a value the page rewrote"),
                           ("#focus", "a focus the page moved")):
        loaded = approve_enter(fragment)
        time.sleep(max(0, loaded + 10 - time.monotonic()))
        asks(f"{what} voids the approval", ENTER)

    # A line break half way: what is typed stays, once.
    form()
    seen = asks("a line break asks before it is sent", r"return doghot.type('Bob\n');")
    check("saying how much was typed", "first 3 characters" in seen, seen)
    answer(port=KEYS)
    run(r"return doghot.type('\n');")
    check("the rest is sent, nothing twice", sent() == {"sent/Bob": 1}, sent())
    asks("and only once", r"return doghot.type('\n');")

    form()
    seen = asks("fill with a line break asks",
                r"return doghot.fill({role: 'textbox', name: 'Who'}, 'Eve\n');")
    check("and says to go on with type", "doghot.type" in seen, seen)
    answer(port=KEYS)
    run(r"return doghot.type('\n');")
    check("fill then type sends once", sent() == {"sent/Eve": 1}, sent())

    form()
    seen = run("doghot.fill({role: 'textbox', name: 'Amount'}, '');"
               "return 'VALUE[' + doghot.find({role: 'textbox', name: 'Amount'}).value + ']';")
    check("filling nothing still clears", "VALUE[" in seen and "VALUE[10]" not in seen, seen)

    # Space presses a focused button: asked before anything is typed.
    form()
    run("doghot.click({role: 'textbox', name: 'Amount'}); return doghot.key('Tab');")
    asks("a space on the button asks", "return doghot.type(' x');")
    answer("/deny", KEYS)
    asks_nothing = run("return doghot.key('space');")
    check("the space key is another question", "approval_needed" in asks_nothing and not sent(),
          asks_nothing)


def presses():
    """On a guarded site: one approval never presses twice, and nothing waits."""
    name, port = NAME + "-site", PORT + 5
    start(name, port, "-e", "DOGHOT_VIEWER_URL=http://127.0.0.1:7999", "-e", f"DOGHOT_VIEWER_PIN={PIN}",
          "-e", "DOGHOT_GUARD_ACTIONS=", "-e", "DOGHOT_GUARD_DOMAINS=site")

    def on_box(code, at="{role: 'textbox', name: 'Note'}"):
        """With the approval a click on this site needs."""
        click = f"return doghot.click({at});"
        script(click, port)
        answer(port=port)
        script(click, port)
        return script(code, port)

    script("return doghot.navigate('http://site:8000/notes');", port)
    twice = r"return doghot.type('\n\t\n');"
    seen = on_box(twice)
    check("a line break on a guarded site asks", "approval_needed" in seen, seen)
    answer(port=port)
    seen = script(twice, port)
    time.sleep(1)
    check("its approval does not send the form",
          "approval_needed" in seen and HITS["noted"] == 0, (seen, HITS))

    script("return doghot.navigate('about:blank');", port)
    script("return doghot.navigate('http://site:8000/notes');", port)
    spaced = r"return doghot.type('a b\t c');"
    seen = on_box(spaced)
    check("text with spaces on a guarded site asks", "approval_needed" in seen, seen)
    answer(port=port)
    seen = script(spaced, port)
    time.sleep(1)
    check("its approval does not press the button after a tab",
          "approval_needed" in seen and HITS["noted"] == 0, (seen, HITS))

    script("return doghot.navigate('about:blank');", port)
    script("return doghot.navigate('http://site:8000/notes');", port)
    began = time.monotonic()
    seen = script("return doghot.key('space');", port)
    check("with nothing focused a key fails at once",
          "scroll it into view" in seen and time.monotonic() - began < 20, seen)

    script("return doghot.navigate('http://site:8000/tall');", port)
    seen = on_box(r"return doghot.type('\n');", "'100,400'")
    check("a field taller than the screen is asked about", "approval_needed" in seen, seen)


def fill(credential="shop", field="Password"):
    return (f"const e = doghot.find({{role: 'textbox', name: '{field}'}});"
            f"return doghot.secrets.fill('{credential}', 'password', '#' + e.id);")


def typed():
    time.sleep(1)
    return HITS[f"pw/{SECRET}"] + HITS[f"other/{SECRET}"]


def login():
    for key in [k for k in HITS if k.startswith(("pw/", "other/"))]:
        del HITS[key]
    run("return doghot.navigate('about:blank');")
    run("return doghot.navigate('http://site:8000/login');")


def held_fill(what, code):
    before = typed()
    seen = run(code)
    check(what, "approval_needed" in seen and typed() == before, (seen, HITS))


def passwords():
    login()
    held_fill("a fill that needs approval asks", fill())
    asked = pending(KEYS)
    check("the question names the credential, not its value",
          asked[0]["detail"].startswith("Fill password for 'shop' on")
          and SECRET not in json.dumps(asked), asked)
    answer(port=KEYS)
    seen = run(fill())
    check("one approval clicks and fills", "filled" in seen and typed() == 1, (seen, HITS))

    login()
    held_fill("the approval fills once", fill())
    answer(port=KEYS)
    held_fill("another credential is another question", fill("bank"))
    answer(port=KEYS)
    held_fill("another field is another question", fill("bank", "Other"))
    answer(port=KEYS)
    run("return doghot.click({role: 'textbox', name: 'User'});")
    held_fill("doing something else voids it", fill("bank", "Other"))
    answer(port=KEYS)
    login()
    held_fill("a reload voids the fill", fill("bank", "Other"))
    answer("/deny", KEYS)
    seen = run(fill("bank", "Other"))
    check("a rejected fill is not done", "rejected_by_human" in seen and typed() == 0, seen)

    seen = run(fill("free"))
    check("a credential that asks nothing fills at once", "filled" in seen and typed() == 1, seen)

    logs = subprocess.run(["docker", "logs", NAME + "-keys"], text=True, capture_output=True)
    trail = request("/audit", port=KEYS)
    check("the secret is in no answer, log or audit",
          not any(SECRET in text for text in [*SEEN, trail, logs.stdout, logs.stderr]))


def remote_only_domains():
    """A frame of another site cannot be told apart, so the click waits."""
    name, port = NAME + "-framed", PORT + 2
    start(name, port, "-e", "DOGHOT_VIEWER_URL=http://127.0.0.1:7999", "-e", f"DOGHOT_VIEWER_PIN={PIN}",
          "-e", "DOGHOT_GUARD_ACTIONS=", "-e", "DOGHOT_GUARD_DOMAINS=framed",
          "-e", "DOGHOT_APPROVAL_TTL_SECS=5")
    open_page(port, "framed:8000/frame")
    time.sleep(2)
    before = clicks()
    seen = script("return doghot.click('100,150');", port)
    check("a click in a frame of another site waits and gives up",
          "approval_timed_out" in seen and clicks() == before, seen)
    seen = script(where("Grab") + "return doghot.drag(at, '100,150');", port)
    check("so does a drag that ends in one",
          "approval_timed_out" in seen and clicks() == before, seen)


DOOR = "http://127.0.0.1:7999"


class Stay(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


def viewer(path, data=None, cookie="", origin=DOOR, kind="application/json"):
    """The published viewer, as a person's browser would call it."""
    headers = {"Cookie": cookie, "Content-Type": kind}
    if origin:
        headers["Origin"] = origin
    req = urllib.request.Request(DOOR + path, data, headers)
    try:
        with urllib.request.build_opener(Stay).open(req, timeout=20) as reply:
            return reply.status, reply.headers, reply.read().decode()
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read().decode()


def help_code():
    seen = script("return doghot.handoff('I want to pay').code;")
    return re.search(r"[A-Z2-9]{4}-[A-Z2-9]{4}", seen).group(0)


def from_the_link():
    """The person answers on the viewer, with its own session and origin."""
    open_page()
    before = clicks()
    held("asks before the link", script(pay()), before)
    code = help_code()
    for pin in ("", "a-wrong-guess"):
        _, headers, _ = sign_in(code, pin)
        check(f"the code alone does not sign in ({pin!r})",
              "Set-Cookie" not in headers and "failed" in headers.get("Location", ""), str(headers))
    status, headers, _ = sign_in(code, PIN)
    cookie = headers.get("Set-Cookie", "").split(";")[0]
    check("the code signs in", status == 303 and cookie.startswith("doghot_viewer="), status)

    status, _, body = viewer("/viewer/approval", cookie=cookie)
    asked = json.loads(body)["question"]
    check("the question says what and where",
          asked["detail"].startswith("Click button") and "Pay" in asked["detail"]
          and asked["address"] == "http://site:8000/shop" and not asked["stale"], body[:600])
    picture = asked["picture"] or {}
    marks = picture.get("marks", [])
    check("with a picture and the point on it",
          len(picture.get("jpeg", "")) > 1000 and len(marks) == 1
          and all(0 < side < 1 for side in marks[0]), marks)
    _, _, again = viewer(f"/viewer/approval?have={asked['id']}", cookie=cookie)
    check("the picture is sent once", json.loads(again)["question"]["picture"] is None)

    yes = json.dumps({"id": asked["id"], "approve": True}).encode()
    check("nothing to see without a session", viewer("/viewer/approval")[0] == 401)
    check("no answer without a session", viewer("/viewer/approval", yes)[0] == 401)
    for origin in ("", "http://evil.test"):
        check(f"no answer from the origin {origin!r}",
              viewer("/viewer/approval", yes, cookie, origin)[0] == 403)
    check("the agent's routes are not published",
          viewer("/approve", yes, cookie)[0] in (404, 405))
    other = json.dumps({"id": "0" * 32, "approve": True}).encode()
    check("another id answers nothing", viewer("/viewer/approval", other, cookie)[0] == 409)

    help_code()
    check("asking for help again keeps the person signed in",
          viewer("/viewer/approval", cookie=cookie)[0] == 200)
    check("the answer is taken", viewer("/viewer/approval", yes, cookie)[0] == 200)
    seen = script(pay())
    check("an approval from the link clicks once", clicks() == before + 1, (seen, HITS))

    script("return doghot.navigate('about:blank');")
    open_page(address="site:8000/shop#leaves")
    loaded = time.monotonic()
    held("another question", script(pay()), before + 1)
    time.sleep(max(0, loaded + 14 - time.monotonic()))
    _, _, body = viewer("/viewer/approval", cookie=cookie)
    check("a question about a page that is gone says so",
          json.loads(body)["question"]["stale"] is True, body[:300])
    voided()
    in_a_browser()
    locked()


def sign_in(code, pin):
    form = urllib.parse.urlencode({"code": code, "pin": pin}).encode()
    return viewer("/viewer/login", form, kind="application/x-www-form-urlencoded")


def voided():
    """What was approved is lost when the agent does something else first."""
    for what, between in (
            ("typing in a field", "doghot.fill({role: 'textbox', name: 'Amount'}, '10000');"),
            ("another click", "doghot.click({role: 'button', name: 'Plus'});"),
            ("scrolling", "doghot.scroll(1);")):
        open_page()
        script(pay())
        answer()
        script("return " + between)
        before = clicks()
        held(f"{what} voids the approval", script(pay()), before)


def in_a_browser():
    """The published page, as a person sees it."""
    from playwright.sync_api import sync_playwright
    open_page()
    script(pay())
    code = help_code()
    with sync_playwright() as play:
        browser = play.chromium.launch(channel="chrome")
        page = browser.new_page(viewport={"width": 390, "height": 844})
        page.goto(DOOR)
        page.fill("input[name=code]", code)
        page.fill("#door-pin", PIN)
        page.click("#door-form button")
        page.wait_for_selector("#ask", state="visible")
        check("the page shows the question with a marked picture",
              "Pay" in page.inner_text("#ask-detail") and page.locator("#ask-picture span").count() == 1)
        check("its buttons wait a moment", page.eval_on_selector("#ask-buttons", "e => e.inert"))
        script(pay(1))
        page.wait_for_selector("#ask-next", state="visible")
        check("another question does not slide under the finger",
              not page.is_visible("#ask-yes") and "changed" in page.inner_text("#ask-state"))
        page.click("#ask-next")
        page.wait_for_selector("#ask-yes", state="visible")
        page.click("#ask-close")
        page.click("#ask-back")
        check("the request can be gone back to", page.is_visible("#ask-yes"))
        page.click("#ask-close")
        script("return doghot.navigate('http://site:8000/shop');")
        page.wait_for_timeout(3000)
        script(pay())
        page.wait_for_selector("#ask-yes", state="visible")
        check("after a closed request is withdrawn the next one shows", page.is_visible("#ask"))
        script("return doghot.navigate('http://site:8000/shop');")
        page.wait_for_function("document.querySelector('#ask-state').textContent.includes('withdrawn')")
        check("a withdrawn question stays and says so",
              page.is_visible("#ask") and not page.is_visible("#ask-yes"))
        script(pay())
        page.click("#ask-next")
        page.wait_for_selector("#ask-yes", state="visible")
        before = clicks()
        page.click("#ask-yes")
        page.wait_for_selector("#ask", state="hidden")
        seen = script(pay())
        check("approved on the page, clicked once", clicks() == before + 1, (seen, HITS))
        browser.close()


def locked():
    code = help_code()
    for _ in range(5):
        sign_in(code, "a-wrong-guess")
    _, headers, _ = sign_in(help_code(), PIN)
    check("wrong PINs lock the door, whatever new code is asked",
          "locked" in headers.get("Location", ""), str(headers))


KEY_DOOR = "http://localhost:7998"


def virtual_phone(context, page):
    """A security key inside the browser that always says the owner is there."""
    cdp = context.new_cdp_session(page)
    cdp.send("WebAuthn.enable")
    cdp.send("WebAuthn.addVirtualAuthenticator", {"options": {
        "protocol": "ctap2", "transport": "internal", "hasResidentKey": True,
        "hasUserVerification": True, "isUserVerified": True,
        "automaticPresenceSimulation": True}})


def security_key():
    """Code and PIN once to make the key; from then on only the key opens."""
    from playwright.sync_api import sync_playwright
    name, port = NAME + "-passkey", PORT + 7
    start(name, port, "-e", f"DOGHOT_VIEWER_URL={KEY_DOOR}", "-e", f"DOGHOT_VIEWER_PIN={PIN}",
          "-e", "DOGHOT_VIEWER_ADDR=0.0.0.0:7310", "-p", "127.0.0.1:7998:7310")

    def handoff():
        return script("return 'CODE[' + String(doghot.handoff('I want to pay').code) + ']';",
                      port).split("CODE[")[1].split("]")[0]

    open_page(port)
    with sync_playwright() as play:
        browser = play.chromium.launch(channel="chrome")
        phone = browser.new_context(viewport={"width": 390, "height": 844})
        page = phone.new_page()
        virtual_phone(phone, page)
        code = handoff()
        page.goto(KEY_DOOR)
        page.fill("input[name=code]", code)
        page.fill("#door-pin", PIN)
        page.click("#door-form button")
        page.wait_for_selector("#new-key", state="visible")
        height = page.eval_on_selector("#desktop", "e => e.clientHeight")
        check("on a phone the screen keeps its place under the bar", height > 500, height)
        page.click("#new-key")
        page.wait_for_selector("#new-key", state="hidden")
        saved = docker("exec", name, "cat", "/data/state/passkey.json")
        check("the key is saved", '"rp_id":"localhost"' in saved, saved)

        page.click("#help-done")
        page.wait_for_selector("#door", state="visible")
        code = handoff()
        check("the code is still sent for other devices", re.fullmatch(r"[A-Z2-9]{4}-[A-Z2-9]{4}", code), code)
        form = urllib.parse.urlencode({"code": code, "pin": ""}).encode()
        req = urllib.request.Request(KEY_DOOR + "/viewer/login", form, {
            "Origin": KEY_DOOR, "Content-Type": "application/x-www-form-urlencoded"})
        try:
            urllib.request.build_opener(Stay).open(req, timeout=20)
        except urllib.error.HTTPError as error:
            headers = error.headers
        check("and alone it opens nothing",
              "Set-Cookie" not in headers and "failed" in headers.get("Location", ""), str(headers))

        laptop = browser.new_context()
        other = laptop.new_page()
        virtual_phone(laptop, other)
        other.goto(KEY_DOOR)
        other.click("#door-key")
        other.wait_for_function(
            "document.querySelector('#door-msg').textContent.includes('did not unlock')",
            timeout=90000)
        check("a device without a key does not get in", not other.is_visible("#help-bar"))
        other.click("#door-other")
        other.fill("input[name=code]", code)
        other.fill("#door-pin", PIN)
        other.click("#door-form button")
        other.click("#new-key")
        other.wait_for_selector("#new-key", state="hidden")
        saved = docker("exec", name, "cat", "/data/state/passkey.json")
        check("with code and PIN it gets its own key", saved.count('"rp_id"') == 2, saved)
        other.click("#help-done")
        other.wait_for_selector("#door", state="visible")
        handoff()
        other.goto(KEY_DOOR)
        other.click("#door-key")
        other.wait_for_selector("#help-bar", state="visible")
        check("and from then on opens with it", other.is_visible("#help-done"))
        other.click("#help-done")
        other.wait_for_selector("#door", state="visible")
        handoff()

        before = clicks()
        held("asks with a key registered", script(pay(), port), before)
        page.goto(KEY_DOOR)
        page.click("#door-key")
        page.wait_for_selector("#ask-yes", state="visible")
        page.wait_for_timeout(1500)
        page.click("#ask-yes")
        page.wait_for_selector("#ask", state="hidden")
        seen = script(pay(), port)
        check("unlocked with the key, approved, clicked once", clicks() == before + 1, (seen, HITS))

        page.click("#help-done")
        page.wait_for_selector("#door", state="visible")
        docker("exec", name, "rm", "/data/state/passkey.json")
        code = handoff()
        check("deleting the key brings the code back", re.fullmatch(r"[A-Z2-9]{4}-[A-Z2-9]{4}", code), code)
        browser.close()


def popup_to_the_viewer():
    """No tab may reach the published address, not just the agent's own."""
    name, port = NAME + "-popup", PORT + 3
    start(name, port, "-e", "DOGHOT_VIEWER_URL=https://framed", "-e", f"DOGHOT_VIEWER_PIN={PIN}")
    open_page(port, "site:8000/popup")
    for button in ("Elsewhere", "Door"):
        script(f"return doghot.click({{role: 'button', name: '{button}'}});", port)
        time.sleep(3)
        script("return doghot.tabs.activate(0);", port)
        script("return doghot.navigate('http://site:8000/popup');", port)
    check("a popup reaches another site", HITS["elsewhere"] > 0, HITS)
    check("a popup does not reach the viewer's host", HITS["door"] == 0, HITS)


def bypasses():
    """Ways an audit found to act without, or beyond, what a person approved."""
    name, port = NAME + "-bypass", PORT + 6
    start(name, port, "-e", "DOGHOT_VIEWER_URL=http://127.0.0.1:7999", "-e", f"DOGHOT_VIEWER_PIN={PIN}")

    def fresh(path):
        script("return doghot.navigate('about:blank');", port)
        script(f"return doghot.navigate('http://site:8000{path}');", port)

    def untouched(what, hit, seen, wanted="approval_needed"):
        time.sleep(1)
        check(what, wanted in seen and HITS[hit] == 0, (seen, HITS))

    fresh("/total")
    click = "return doghot.click({role: 'button', name: 'Pay now'});"
    script(click, port)
    answer(port=port)
    script("return doghot.move('600,700');", port)
    untouched("moving the mouse drops the approval", "total", script(click, port))

    fresh("/drop")
    drag = ("const at = n => '#' + doghot.find({role: 'button', name: n}).id;"
            "return doghot.drag(at('Card A'), at('Delete zone, pay'));")
    untouched("dropping on a guarded thing asks", "dropped", script(drag, port))
    check("and the person sees where", "Delete zone" in str(pending(port)), pending(port))

    fresh("/confirm")
    script("doghot.click({role: 'button', name: 'Continue'}); return 1;", port)
    seen = script("return doghot.dialog(true);", port)
    untouched("a dialog about paying is not accepted", "confirmed", seen, "needs a person")
    script("return doghot.dialog(false);", port)

    for how in ("doghot.key('Return')", "doghot.type('hi\\n')"):
        fresh("/chat")
        script("return doghot.click({role: 'textbox', name: 'Message'});", port)
        untouched(f"Enter in a message box asks: {how}", "chat", script(f"return {how};", port))

    fresh("/access")
    untouched("an access key of a guarded button is refused", "access",
              script("return doghot.key('alt+p');", port), "needs approval")

    fresh("/label")
    untouched("the label of a guarded button asks", "label", script("return doghot.click('600,300');", port))

    for path, box in (("/plain", "plain"), ("/rich", "rich"), ("/scripted", "scripted")):
        fresh(path)
        script("return doghot.click('#' + doghot.find({name: 'Say'}).id);", port)
        untouched(f"Enter sends nowhere unasked: {box}", box, script("return doghot.key('Return');", port))

    fresh("/alias")
    untouched("a button that says Pay asks whatever it is called", "alias",
              script("return doghot.click({role: 'button', name: 'Continue'});", port))
    untouched("so does its access key", "alias", script("return doghot.key('alt+q');", port), "needs approval")

    fresh("/chat")
    script("return doghot.click({role: 'textbox', name: 'Message'});", port)
    seen = script("return doghot.type('¿Qué tal?\\né ñandú 日本 🙂\\nfin');", port)
    time.sleep(1)
    check("a message of several lines is written without asking or sending",
          "typed" in seen and "approval" not in seen and HITS["chat"] == 0, (seen, HITS))

    fresh("/finder")
    seen = script("doghot.click({role: 'textbox', name: 'Buscar'}); doghot.type('gatos negros'); return doghot.key('Return');", port)
    time.sleep(1)
    check("a search box asks nothing though its area mentions deleting",
          "approval" not in seen and HITS["searched"] == 1, (seen, HITS))

    fresh("/jump")
    script("return doghot.click({role: 'textbox', name: 'Code'});", port)
    untouched("a space after the focus jumps asks", "jumped", script("return doghot.type('1234 ');", port))


def main():
    start(NAME, PORT, "-e", f"DOGHOT_VIEWER_URL={DOOR}", "-e", f"DOGHOT_VIEWER_PIN={PIN}", "-e", "DOGHOT_VIEWER_ADDR=0.0.0.0:7310",
          "-p", "127.0.0.1:7999:7310")
    open_page()
    began = time.monotonic()
    first = script(pay())
    held("a guarded click returns at once", first, 0)
    check("it did not wait for the person", time.monotonic() - began < 20)
    ids = [a["id"] for a in pending()]
    held("repeating while unanswered does not click", script(pay()), 0)
    check("and asks the same question", [a["id"] for a in pending()] == ids, pending())

    answer()
    check("approving alone clicks nothing", clicks() == 0, HITS)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        both = list(pool.map(script, [pay(), pay()]))
    check("two repeats at once click once", clicks() == 1 and HITS["a"] == 1, (both, HITS))
    held("the approval works once", script(pay()), 1)

    answer("/deny")
    seen = script(pay())
    check("a rejected click is not done", "rejected_by_human" in seen and clicks() == 1, seen)

    open_page()
    held("asks after a new load", script(pay()), 1)
    answer()
    open_page()
    held("a reload voids the approval", script(pay()), 1)

    answer()
    script("return doghot.click({role: 'button', name: 'Jump'});")
    held("another fragment of the address voids it", script(pay()), 1)

    answer()
    held("another button of the same name is another question", script(pay(1)), 1)

    answer()
    held("the right button is not what was approved", script(pay(1, ", {button: 'right'}")), 1)

    held("back to the left button", script(pay()), 1)
    answer()
    script("return doghot.click({role: 'button', name: 'Rename'});")
    held("a renamed button voids it", script(pay()), 1)

    answer()
    # The order of the tabs is the browser's, so look where each switch lands.
    back = script("doghot.tabs.new('about:blank'); doghot.tabs.activate(1);"
                  "if (!doghot.url().includes('/shop')) doghot.tabs.activate(0);"
                  # A parked tab is loaded again when the agent comes back to it.
                  "doghot.waitFor({role: 'button', name: 'Rename'}); return doghot.url();")
    check("back on the shop after another tab", "/shop" in back, back)
    held("changing tab and coming back voids it", script(pay()), 1)

    answer()
    seen = script(pay())
    check("the approved click is done on the repeat", clicks() == 2, (seen, HITS))

    keys()
    passwords()
    presses()
    rows()
    from_the_link()
    edge()
    remote_only_domains()
    bypasses()
    popup_to_the_viewer()
    security_key()

    # Nobody can answer from afar: it waits, as before.
    start(NAME + "-local", PORT + 1, "-e", "DOGHOT_APPROVAL_TTL_SECS=5", *vault())
    open_page(PORT + 1)
    before = clicks()
    seen = script(pay(), PORT + 1)
    check("without a remote viewer it waits and gives up", "approval_timed_out" in seen and clicks() == before, seen)
    local = PORT + 1

    def approved_once(code):
        """One yes while the action waits; a second question is left to expire."""
        with concurrent.futures.ThreadPoolExecutor() as pool:
            action = pool.submit(script, code, local)
            for _ in range(100):
                if pending(local) or action.done():
                    break
                time.sleep(0.1)
            answer(port=local)
            return action.result()

    for text, what in ((r"Bob\n", "one approval types and sends, as before"),
                       (r"\n\n", "one approval never sends twice")):
        for key in [k for k in HITS if k.startswith("sent/")]:
            del HITS[key]
        script("return doghot.navigate('about:blank');", local)
        script("return doghot.navigate('http://site:8000/keys');", local)
        script("return doghot.click({role: 'textbox', name: 'Who'});", local)
        seen = approved_once(f"return doghot.type('{text}');")
        check(what, sum(sent().values()) == 1, (seen, sent()))
    script("return doghot.navigate('about:blank');", local)
    script("return doghot.navigate('http://site:8000/keys');", local)
    script("return doghot.click({role: 'textbox', name: 'Who'});", local)
    before = sent()
    seen = script(ENTER, local)
    check("so does a key", "approval_timed_out" in seen and sent() == before, seen)
    script("return doghot.navigate('http://site:8000/login');", local)
    before = typed()
    seen = script(fill(), local)
    check("and a fill", "approval_timed_out" in seen and typed() == before, seen)


if __name__ == "__main__":
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        main()
    finally:
        for name in (NAME, NAME + "-local", NAME + "-framed", NAME + "-popup", NAME + "-keys",
                     NAME + "-site", NAME + "-bypass",
                     NAME + "-passkey"):
            if FAILED:
                print(subprocess.run(["docker", "logs", "--tail", "40", name], text=True,
                                     capture_output=True).stdout)
            subprocess.run(["docker", "rm", "-f", name], capture_output=True)
    sys.exit(f"{len(FAILED)} failed" if FAILED else 0)
