#!/usr/bin/env python3
"""RAM of the whole container with a big page open, under `cdp` and `extension`.

Usage: ram.py IMAGE. It only reports, except above the limit set for the big
page in compact mode."""
import http.server
import statistics
import sys
import threading
import time

import test

sys.path.insert(0, str(test.ROOT / "bench"))
from ram import read_cgroup  # noqa: E402

LIMIT = 215


def section(n):
    rows = "".join(f"<tr><td>{n}.{i}</td><td>Item number {i} of section {n}</td>"
                   f"<td><a href='/item/{n}/{i}'>open</a> <button>Add</button></td></tr>" for i in range(20))
    return (f"<h2>Section {n}</h2><p>{'Some text about this section. ' * 12}</p>"
            f"<label>Note {n} <input></label><table>{rows}</table>")


BIG = "<!doctype html><title>Big</title><h1>Big page</h1>" + "".join(map(section, range(150)))


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(BIG.encode())

    def log_message(self, *_):
        pass


def measure(driver, compact):
    test.docker("volume", "create", test.VOLUME)
    try:
        test.docker("run", "-d", "--name", test.NAME, "--shm-size=512m", "--cap-drop", "ALL",
                    "--security-opt", "no-new-privileges",
                    "--security-opt", f"seccomp={test.ROOT}/docker/seccomp-doghot.json",
                    "--add-host", "site:host-gateway", "-p", "127.0.0.1:7300:7300",
                    "-v", f"{test.VOLUME}:/data",
                    "-e", f"DOGHOT_TOKEN_AGENT={test.AGENT}", "-e", f"DOGHOT_TOKEN_HUMAN={test.HUMAN}",
                    "-e", f"DOGHOT_DRIVER={driver}", "-e", f"DOGHOT_ULTRA_COMPACT={compact}",
                    "-e", "DOGHOT_ALLOW_PRIVATE_HOSTS=site", test.IMAGE)
        assert test.healthy(), test.log()
        time.sleep(15)
        idle = read_cgroup(test.NAME)["working_set_mb"]
        answer = test.script("return doghot.try(() => doghot.navigate('http://site:8000/big'));")
        assert "site:8000/big" in test.script("return doghot.url();"), answer
        time.sleep(15)
        return idle, read_cgroup(test.NAME)["working_set_mb"]
    finally:
        test.docker("rm", "-f", test.NAME)
        test.docker("volume", "rm", test.VOLUME)


def main():
    server = http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    for compact in ("false", "true"):
        for driver in ("cdp", "extension"):
            runs = [measure(driver, compact) for _ in range(3)]
            idle, big = (statistics.median(run[i] for run in runs) for i in (0, 1))
            print(f"RAM {driver} compact={compact}: idle {idle}, big page {big} MiB  {runs}", flush=True)
            if driver == "extension" and compact == "true":
                test.check(f"the big page stays under {LIMIT} MiB", big <= LIMIT, big)
    sys.exit(f"failed: {test.FAILED}" if test.FAILED else 0)


if __name__ == "__main__":
    main()
