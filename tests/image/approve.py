#!/usr/bin/env python3
"""Approvals with a remote viewer configured: the click does not wait, and is
done once, on the repeat, only if nothing changed. The page counts real clicks.
Takes the image as argument."""
import concurrent.futures
import http.server
import json
import subprocess
import sys
import threading
import time
import urllib.request
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAME, PORT = "doghot-approve", 7600
AGENT = "approve-test-agent-token-000000000"
HUMAN = "approve-test-human-token-000000000"
HITS = Counter()
FAILED = []
PAGE = """<!doctype html><html lang=en><title>Shop</title>
<button id=a onclick="hit('a')">Pay</button> <button onclick="hit('b')">Pay</button>
<p><button onclick="a.textContent='Pay everything'">Rename</button>
<button onclick="location.hash='other'">Jump</button></p>
<script>function hit(n){fetch('/hit/'+n)}</script>"""


ROW = """<p style="height:30px;margin:0"><button onclick="hit('row')">Pay</button></p>"""
PAGES = {
    "/shop": PAGE,
    # Buttons that change the list so that another row takes the first one's box.
    "/rows": """<!doctype html><title>Rows</title><button onclick="list.firstElementChild.remove()">Shift</button>
<button onclick="list.prepend(list.firstElementChild.cloneNode(true))">Insert</button>
<div id=list>""" + ROW * 4 + """</div><script>function hit(n){fetch('/hit/'+n)}</script>""",
    "/gone": """<!doctype html><title>Gone</title><div>""" + ROW.replace("'row')", "'gone');this.parentNode.remove()") * 3
             + """</div><script>function hit(n){fetch('/hit/'+n)}</script>""",
    "/drag": """<!doctype html><title>Drag</title><p><button onmousedown="hit('drag')">Pay token</button></p>
<p><button id=dest>Cart</button> <button onclick="dest.replaceWith(dest.cloneNode(true))">Swap</button></p>
<script>function hit(n){fetch('/hit/'+n)}</script>""",
    "/grow": """<!doctype html><title>Grow</title><style>button:hover{transform:translateY(-3px) scale(1.15)}</style>
<p><button onclick="fetch('/hit/grow')">Pay</button></p>""",
    "/frame": """<!doctype html><title>Frame</title><iframe src="http://other:8000/inner" width=300 height=120></iframe>
<button onmousedown="fetch('/hit/dragframe')">Grab</button>""",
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


def answer(path="/approve"):
    asked = pending()
    check("one question is waiting", len(asked) == 1, asked)
    if asked:
        request(path, {"id": asked[0]["id"]})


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
    for change in ("Shift", "Insert"):
        open_page(address="site:8000/rows")
        at = point("Pay")
        before = clicks()
        held(f"a row asks ({change})", script(f"return doghot.click('{at}');"), before)
        answer()
        script(f"return doghot.click({{role: 'button', name: '{change}'}});")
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
    ends = point("Pay token"), point("Cart")
    drag = f"return doghot.drag('{ends[0]}', '{ends[1]}');"
    before = clicks()
    held("a drag asks", script(drag), before)
    answer()
    script("return doghot.click({role: 'button', name: 'Swap'});")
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


def remote_only_domains():
    """A frame of another site cannot be told apart, so the click waits."""
    name, port = NAME + "-framed", PORT + 2
    start(name, port, "-e", "DOGHOT_VIEWER_URL=http://127.0.0.1:7999",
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


def main():
    start(NAME, PORT, "-e", "DOGHOT_VIEWER_URL=http://127.0.0.1:7999")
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
                  "return doghot.url();")
    check("back on the shop after another tab", "/shop" in back, back)
    held("changing tab and coming back voids it", script(pay()), 1)

    answer()
    seen = script(pay())
    check("the approved click is done on the repeat", clicks() == 2, (seen, HITS))

    rows()
    remote_only_domains()

    # Nobody can answer from afar: it waits, as before.
    start(NAME + "-local", PORT + 1, "-e", "DOGHOT_APPROVAL_TTL_SECS=5")
    open_page(PORT + 1)
    before = clicks()
    seen = script(pay(), PORT + 1)
    check("without a remote viewer it waits and gives up", "approval_timed_out" in seen and clicks() == before, seen)


if __name__ == "__main__":
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        main()
    finally:
        for name in (NAME, NAME + "-local", NAME + "-framed"):
            if FAILED:
                print(subprocess.run(["docker", "logs", "--tail", "40", name], text=True,
                                     capture_output=True).stdout)
            subprocess.run(["docker", "rm", "-f", name], capture_output=True)
    sys.exit(f"{len(FAILED)} failed" if FAILED else 0)
