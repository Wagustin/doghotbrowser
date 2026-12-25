#!/usr/bin/env python3
"""Does a navigation the extension asks for look like one a person typed?

The computer driver types in the address bar, so it is the reference. Every
request header, in order, is compared for the same trip under both drivers."""
import http.server
import json
import sys
import tempfile
import threading
import time
import urllib.parse
from pathlib import Path

import test

SEEN = {}
# Chromium only sends Sec-Fetch headers to origins it trusts, and plain HTTP to
# another machine is not one. This policy is for the test alone.
TRUSTED = {"OverrideSecurityRestrictionsOnInsecureOrigin": ["http://site:8000", "http://other:8000"]}


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        tag = urllib.parse.parse_qs(url.query).get("case", [""])[0]
        if url.path == "/log" and tag:
            SEEN.setdefault(tag, []).append([(k, v) for k, v in self.headers.items()])
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        if url.path == "/set":
            for rule in ("Strict", "Lax"):
                self.send_header("Set-Cookie", f"{rule.lower()}=1; SameSite={rule}; Max-Age=600; Path=/")
        self.end_headers()
        self.wfile.write(f"<!doctype html><title>{url.path}</title><p>{url.path} {tag}</p>".encode())

    def log_message(self, *_):
        pass


def go(address):
    test.script(f"return doghot.try(() => doghot.navigate('{address}'));")
    time.sleep(1.5)


def trips():
    """Goes through the same cases and returns what the server got."""
    SEEN.clear()
    log = "http://site:8000/log?case="
    go("http://site:8000/set")
    go("about:blank")
    go(log + "from-blank")
    go(log + "same-site")
    go("http://other:8000/page")
    go(log + "cross-site")
    answer = test.script(f"return doghot.try(() => doghot.tabs.new('{log}new-tab'));")
    print("tabs.new answered:", answer[:300], flush=True)
    time.sleep(2)
    return dict(SEEN)


def main():
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    results = {}
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as policy:
        json.dump(TRUSTED, policy)
    Path(policy.name).chmod(0o644)
    for driver in ("computer", "extension"):
        test.docker("volume", "create", test.VOLUME)
        try:
            test.docker("run", "-d", "--name", test.NAME, "--shm-size=512m", "--cap-drop", "ALL",
                        "--security-opt", "no-new-privileges",
                        "--security-opt", f"seccomp={test.ROOT}/docker/seccomp-doghot.json",
                        "--add-host", "site:host-gateway", "--add-host", "other:host-gateway",
                        "-p", "127.0.0.1:7300:7300", "-v", f"{test.VOLUME}:/data",
                        "-v", f"{policy.name}:/etc/chromium/policies/managed/test.json:ro",
                        "-e", f"DOGHOT_TOKEN_AGENT={test.AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={test.HUMAN}",
                        "-e", f"DOGHOT_DRIVER={driver}", "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site,other",
                        test.IMAGE)
            test.check(f"{driver}: healthy", test.healthy(), test.log())
            results[driver] = trips()
        finally:
            test.docker("rm", "-f", test.NAME)
            test.docker("volume", "rm", test.VOLUME)
    for case in ("from-blank", "same-site", "cross-site", "new-tab"):
        typed, asked = (results[d].get(case, []) for d in ("computer", "extension"))
        print(f"\n== {case}: {len(typed)} request(s) typed, {len(asked)} asked")
        for driver, got in (("typed", typed), ("asked", asked)):
            print(f"  {driver}: {json.dumps(got[-1] if got else None)}")
        test.check(f"{case}: the browser sent Sec-Fetch headers",
                   bool(typed) and any(name.lower() == "sec-fetch-site" for name, _ in typed[-1]))
        test.check(f"{case}: one request each", len(typed) == len(asked) == 1, (typed, asked))
        test.check(f"{case}: same headers", bool(typed) and bool(asked) and typed[-1] == asked[-1])
    sys.exit(f"differ: {test.FAILED}" if test.FAILED else 0)


if __name__ == "__main__":
    main()
