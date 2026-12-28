#!/usr/bin/env python3
"""Checks secrets and approvals with DOGHOT_DRIVER=computer, using a made-up
vault and a browser started with --lang=es. Takes the image as argument."""
import concurrent.futures
import http.server
import json
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

import test as base
from test import check, docker

NAME = "doghot-computer-guarded"
PORT = 7500
PASSWORD = "Zx$9kVault7q"
READ = "return doghot.read();"
PAGES = {
    "/login": """<title>Login</title><p><label>User <input id=u></label> <label>Password <input id=p type=password></label>
<label>Fixed <input type=password readonly></label></p>
<p><button onclick="r.textContent=u.value=='ana.test'&&p.value=='SECRET'?'LOGIN_OK':'LOGIN_BAD'">Sign in</button>
<button onclick="p.type='text';p.setAttribute('aria-label','Pay code')">Show</button>
<button onclick="open('/popup','','width=500,height=300')">Window</button>
<button onclick="open('http://guarded:8000/popup','','width=500,height=300')">Foreign</button></p>
<p id=n>typed 0</p><p id=r></p><iframe src="/framed" height=80></iframe>
<script>p.oninput=()=>n.textContent='typed '+p.value.length;
if(location.search)setTimeout(()=>location='http://guarded:8000/login',9000)</script>""".replace("SECRET", PASSWORD),
    "/steal": """<p><input type=password aria-label=Password oninput="u.focus()"> <input id=u aria-label=Other></p>
<p id=n>stolen 0</p><script>u.oninput=()=>n.textContent='stolen '+u.value.length</script>""",
    "/bottom": """<title>Shop</title><p id=o style="position:fixed;top:0">nothing pressed</p><p style="height:3000px">long</p>
<button style="position:fixed;bottom:0;left:0;width:100%;height:60px" onclick="o.textContent='paid'">Pay</button>""",
    "/framed": """<label>Framed <input type=password oninput="f.textContent='framed typed'"></label><p id=f></p>""",
    "/popup": """<title>Popup</title><label>Code <input type=password oninput="n.textContent='popup typed '+value.length"></label>
<p id=n>popup typed 0</p>""",
    "/guard": """<title>Shop</title><p id=o>nothing pressed</p><button onclick="o.textContent='paid'">Pay</button>
<div style="position:relative;height:60px;margin-top:20px"><button style="height:50px;width:200px">Search</button>
<button style="position:absolute;left:0;top:0;height:50px;width:200px" onclick="o.textContent='paid'">Pay all</button></div>
<button onclick="o.textContent='browsed'">Browse</button><textarea aria-label=Notes></textarea>
<script>if(location.search)setTimeout(()=>location='/inner',9000)</script>""",
}


def script(code):
    return base.run_script(code, PORT)


def until(code, wanted, seconds=10):
    return base.until(code, wanted, script, seconds)


def human(path, body=None):
    request = urllib.request.Request(
        f"http://127.0.0.1:{PORT}{path}", None if body is None else json.dumps(body).encode(),
        {"Authorization": f"Bearer {base.HUMAN}", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=10) as reply:
        return json.loads(reply.read() or b"null")


def decide(code, decision, wait=0):
    """Runs a script that needs an approval; returns the request and the answer."""
    with concurrent.futures.ThreadPoolExecutor() as pool:
        answer = pool.submit(script, code)
        asked = None
        while asked is None and not answer.done():
            asked = next(iter(human("/approvals")), None)
            time.sleep(0.2)
        if asked:
            time.sleep(wait)
            human(decision, {"id": asked["id"]})
        return json.dumps(asked), answer.result()


def page(address):
    return script(f"return doghot.navigate('http://{address}');")


def fill(name, field="password", credential="shop"):
    return ("const e = doghot.find({role: 'textbox', name: '" + name + "'});"
            f"return doghot.secrets.fill('{credential}', '{field}', '#' + e.id);")


def click(name):
    return "return doghot.click({role: 'button', name: '" + name + "'});"


def start():
    entry = {"username": "ana.test", "password": PASSWORD, "origins": ["http://site:8000"]}
    vault = Path(tempfile.mkdtemp()) / "vault.json"
    vault.write_text(json.dumps({"credentials": [
        {"id": "shop", **entry},
        {"id": "asks", **entry, "require_approval": True},
        {"id": "elsewhere", **entry, "origins": ["http://site"]}]}))
    # The container reads it as another user.
    vault.parent.chmod(0o755)
    vault.chmod(0o644)
    base.start(NAME, "-p", f"127.0.0.1:{PORT}:7300", "-v", f"{vault}:/vault.json:ro",
               "--add-host", "guarded:host-gateway",
               "-e", "DOGHOT_VAULT_FILE=/vault.json",
               "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site,guarded",
               "-e", "DOGHOT_GUARD_ACTIONS=pay", "-e", "DOGHOT_GUARD_DOMAINS=guarded",
               "-e", "DOGHOT_APPROVAL_TTL_SECS=20",
               "-e", "DOGHOT_CHROMIUM_ARGS=--lang=es", "-e", "LANGUAGE=es")
    base.wait_healthy(PORT)


def secrets():
    page("site:8000/login")
    answers = script("return doghot.secrets.list();")
    check("credentials are listed", "shop" in answers and "asks" in answers, answers)
    for name, field, credential in (
            ("User", "password", "shop"), ("Password", "username", "shop"),
            ("Fixed", "password", "shop"), ("Framed", "password", "shop"),
            ("Password", "password", "elsewhere")):
        seen = script(fill(name, field, credential))
        reason = "origin mismatch" if credential == "elsewhere" else "cannot be verified"
        check(f"{field} of {credential} is refused in {name}", reason in seen, seen)
    for point in ("500,20", "500,60"):
        seen = script(f"return doghot.secrets.fill('shop', 'password', '{point}');")
        check(f"a secret is refused on the toolbar at {point}", "cannot be verified" in seen, seen)
    seen = script("return doghot.read() + JSON.stringify(doghot.findAll({role: 'textbox'}));")
    check("the refused fills typed nothing",
          "typed 0" in seen and "framed typed" not in seen and "ana.test" not in seen, seen)

    for button, allowed in (("Window", True), ("Foreign", False)):
        page("site:8000/login")
        script(click(button))
        time.sleep(1)
        # The popup is above the page and has the keyboard when this starts.
        seen = script(fill("Password")) + until(READ, "typed 12")
        check(f"a secret goes to its own window ({button})",
              "filled password" in seen and "typed 12" in seen, seen)
        script("return doghot.tabs.activate(1);")
        seen = until(READ, "popup typed")
        check(f"none of it went to the popup ({button})", "popup typed 0" in seen, seen)
        seen = script(fill("Code")) + script(READ)
        if allowed:
            check("a secret is filled in a popup of its site", "popup typed 12" in seen, seen)
        else:
            check("a secret is refused in a popup of another site",
                  "origin mismatch" in seen and "popup typed 0" in seen, seen)
        script("return doghot.tabs.close(1);")
        seen = until(READ, "# Login")
        check(f"back in the page after closing the popup ({button})", "# Login" in seen, seen)
    page("site:8000/login")

    asked, seen = decide(fill("Password", credential="asks"), "/deny")
    seen += script(READ)
    check("a denied secret is not filled",
          "secrets.fill" in asked and "rejected_by_human" in seen and "typed 0" in seen, asked + seen)
    asked, seen = decide(fill("Password", credential="asks"), "/approve")
    seen += until(READ, "typed 12")
    check("an approved secret is filled",
          "secrets.fill" in asked and "filled password" in seen and "typed 12" in seen, asked + seen)
    page("site:8000/login?leave")
    asked, seen = decide(fill("Password", credential="asks"), "/approve", 11)
    check("a secret is refused when the page left during the approval",
          "origin changed" in seen, asked + seen)

    page("site:8000/login")
    textboxes = "return doghot.findAll({role: 'textbox'});"
    answers += script(fill("User", "username")) + script(fill("Password"))
    answers += script(textboxes) + script("return doghot.view();") + script(READ)
    script(click("Sign in"))
    seen = until(READ, "LOGIN_")
    check("username and password log in", "LOGIN_OK" in seen, answers + seen)
    script(click("Show"))
    seen = until("return doghot.viewJson({});", "[stored secret hidden by doghot]")
    check("a revealed password is redacted", "[stored secret hidden by doghot]" in seen, seen)
    asked, _ = decide("return doghot.click({role: 'textbox', name: 'Pay code'});", "/deny")
    check("an approval does not show a filled password", "Pay code" in asked and PASSWORD not in asked,
          asked.replace(PASSWORD, "PASSWORD"))
    answers += seen + script(textboxes) + script(READ)
    audit = script("return doghot.audit.list();") + json.dumps(human("/audit"))
    check("the audit has the fills", "secrets" in audit, audit)
    check("the password is never returned", PASSWORD not in answers + audit)
    check("the password is not in the log", PASSWORD not in docker("logs", NAME))

    page("site:8000/steal")
    seen = script(fill("Password")) + script(READ)
    typed = [n for n in range(len(PASSWORD)) if f"stolen {n}" in seen]
    check("a password stops when its field loses the focus",
          "lost the keyboard" in seen and typed and typed[-1] <= 3, seen)


def approvals():
    page("site:8000/guard")
    asked, seen = decide(click("Pay"), "/deny")
    seen += script(READ)
    check("a denied click is not done",
          "Pay" in asked and "rejected_by_human" in seen and "nothing pressed" in seen, asked + seen)
    asked, seen = decide(click("Pay"), "/approve")
    seen = until(READ, "paid")
    check("an approved click is done", "Pay" in asked and "paid" in seen, asked + seen)
    for what, name, target in (("by coordinates", "Pay", "(e.x + 5) + ',' + (e.y + 5)"),
                               ("on a covered element", "Search", "'#' + e.id")):
        page("site:8000/guard")
        asked, seen = decide("const e = doghot.find({role: 'button', name: '" + name + "'});"
                             f"return doghot.click({target});", "/deny")
        seen += script(READ)
        check(f"a click {what} waits for approval",
              "Pay" in asked and "nothing pressed" in seen, asked + seen)
    page("site:8000/guard")
    asked, seen = decide("const e = doghot.find({role: 'button', name: 'Pay'});"
                         "return doghot.secrets.fill('shop', 'password', '#' + e.id);", "/deny")
    seen += script(READ)
    check("filling a secret on a button waits for approval",
          "Pay" in asked and "rejected_by_human" in seen and "nothing pressed" in seen, asked + seen)
    page("site:8000/guard")
    docker("exec", NAME, "sh", "-c", "mkdir -p /data/state/uploads && echo a > /data/state/uploads/a.txt")
    asked, seen = decide("const e = doghot.find({role: 'button', name: 'Pay'});"
                         "return doghot.upload('#' + e.id, 'a.txt');", "/deny")
    seen += script(READ)
    check("uploading with a click on a guarded button waits for approval",
          "Pay" in asked and "rejected_by_human" in seen and "nothing pressed" in seen, asked + seen)
    page("site:8000/bottom")
    for point in ("500,1500", "500,66300"):
        seen = script(f"return doghot.click('{point}');") + script(READ)
        check(f"a click off the screen at {point} presses nothing",
              ("outside" in seen or "invalid" in seen) and "nothing pressed" in seen, seen)
    page("site:8000/guard")
    script(click("Browse"))
    seen = until(READ, "browsed")
    check("other clicks need no approval", "browsed" in seen, seen)
    page("site:8000/guard?leave")
    asked, seen = decide(click("Pay"), "/approve", 11)
    check("a click is refused when the page changed during the approval",
          "page changed" in seen, asked + seen)
    page("guarded:8000/guard")
    for what, code in (("click", "doghot.click({role: 'textbox', name: 'Notes'})"),
                       ("space", "doghot.key('space')"),
                       ("line break", "doghot.type('a\\n')")):
        asked, seen = decide(f"return {code};", "/deny")
        check(f"a {what} on a guarded site waits for approval",
              "guarded:8000" in asked and "rejected_by_human" in seen, asked + seen)


def races():
    """The page changes after it was read, or when the mouse arrives."""
    button = "const e = doghot.find({role: 'button', name: 'Continue'}); doghot.key('x');"
    field = "doghot.click({role: 'textbox', name: 'Amount'}); doghot.key('x');"
    focus = "doghot.key('Tab'); doghot.key('x');"
    press = "return doghot.click('#' + e.id);"
    for what, mode, code, asks in (
            ("a button renamed after it was read", "late", button + press, True),
            ("a button renamed when the mouse arrives", "hover", button + press, True),
            ("a button covered after it was read", "cover", button + press, True),
            ("a button that does not change", "none", button + press, False),
            ("Space on a renamed button", "late", focus + "return doghot.key('space');", True),
            ("Enter on a renamed button", "late", focus + "return doghot.key('Return');", True),
            ("Enter in a form with a renamed button", "form", field + "return doghot.key('Return');", True),
            ("a line break in that form", "form", field + "return doghot.type('a b\\n');", True),
            ("Enter in a form without it", "elsewhere", field + "return doghot.key('Return');", False)):
        page(f"site:8000/race?{mode}")
        asked, seen = decide(code, "/deny")
        if asks:
            seen += script(READ)
            good = "Pay" in asked and "rejected_by_human" in seen and "not clicked" in seen
        else:
            seen += until(READ, "# clicked")
            good = asked == "null" and "# clicked" in seen
        check(f"{what}: {'waits for approval' if asks else 'needs no approval'}", good, asked + seen)


def spanish():
    page("site:8000/dialogs")
    script("return doghot.try(() => doghot.click({role: 'button', name: 'Confirm'}));")
    seen = until(READ, "JavaScript dialog open")
    check("a dialog is recognised with --lang=es", "confirm" in seen and "Pay now?" in seen, seen)
    seen = script("return doghot.key('Return');")
    check("a key does not answer a dialog when approvals are on",
          "JavaScript dialog open" in seen, seen)
    script("return doghot.dialog(false);")
    seen = until(READ, "confirm false")
    check("a dialog is answered with --lang=es", "confirm false" in seen, seen)


def main():
    race = Path(__file__).parents[1] / "e2e/guard-race.html"
    PAGES["/race"] = race.read_text().replace("Guarded action", "Pay")
    base.PAGES.update(PAGES)
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), base.Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    start()
    secrets()
    approvals()
    races()
    spanish()
    if base.FAILED:
        raise SystemExit(f"{len(base.FAILED)} checks failed")


if __name__ == "__main__":
    main()
