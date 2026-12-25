#!/usr/bin/env python3
"""Measure container RAM and enforce the configured cgroup budgets."""
import argparse
import json
import pathlib
import subprocess
import sys
import time
import urllib.request
import tomllib


def sh(cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()


def read_cgroup(cid):
    raw_cur = sh(["docker", "exec", cid, "cat", "/sys/fs/cgroup/memory.current"])
    raw_swap = sh(["docker", "exec", cid, "cat", "/sys/fs/cgroup/memory.swap.current"])
    raw_stat = sh(["docker", "exec", cid, "cat", "/sys/fs/cgroup/memory.stat"])
    kv = {}
    for line in raw_stat.splitlines():
        parts = line.split()
        if len(parts) == 2:
            kv[parts[0]] = int(parts[1])
    cur = int(raw_cur)
    inactive = kv.get("inactive_file", 0)
    return {
        "memory_current_mb": round(cur / 1048576, 1),
        "working_set_mb": round(max(0, cur - inactive) / 1048576, 1),
        "anon_mb": round(kv.get("anon", 0) / 1048576, 1),
        "file_mb": round(kv.get("file", 0) / 1048576, 1),
        "shmem_mb": round(kv.get("shmem", 0) / 1048576, 1),
        "swap_mb": round(int(raw_swap) / 1048576, 1),
    }


def read_status(port):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/status", timeout=5) as r:
        return json.loads(r.read().decode())


def mcp_call(port, token, name, args=None):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": {"name": name, "arguments": args or {}}}).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/mcp", data=body,
                                 headers={"Authorization": f"Bearer {token}",
                                          "Content-Type": "application/json"})
    start = time.perf_counter()
    with urllib.request.urlopen(req, timeout=30) as r:
        data = json.loads(r.read().decode())
    return data, round((time.perf_counter() - start) * 1000, 1)


def budget_errors(phase, measured, limits):
    return [f"{phase}.{key}={measured[key]} > {limit}"
            for key, limit in limits.items()
            if key in measured and measured[key] > limit]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("container")
    parser.add_argument("port", nargs="?", type=int, default=7300)
    parser.add_argument("agent_token", nargs="?", default="")
    parser.add_argument("--budget", type=pathlib.Path)
    args = parser.parse_args()
    cid = sh(["docker", "inspect", "--format", "{{.Id}}", args.container])
    status = read_status(args.port)
    report = {"container": args.container, "status_memory": status.get("memory"),
              "status_rest": status.get("rest")}
    if args.budget:
        budgets = tomllib.loads(args.budget.read_text())
        failures = []
        active = read_cgroup(cid)
        active["pss_mb"] = (report["status_memory"] or {}).get("pss_mb", 0)
        report["active"] = active
        failures.extend(budget_errors("active", active, budgets["active"]))
        rest = report["status_rest"] or {}
        deadline = time.monotonic() + 90
        while rest.get("state") != "light" and time.monotonic() < deadline:
            time.sleep(2)
            status = read_status(args.port)
            report["status_rest"] = status.get("rest")
            rest = report["status_rest"] or {}
        light = read_cgroup(cid)
        light["pss_mb"] = (status.get("memory") or {}).get("pss_mb", 0)
        report["light"] = light
        if rest.get("state") != "light":
            failures.append("container did not reach light rest")
        failures.extend(budget_errors("light", light, budgets["light"]))
        deadline = time.monotonic() + 180
        while not rest.get("hibernated") and time.monotonic() < deadline:
            time.sleep(2)
            status = read_status(args.port)
            report["status_rest"] = status.get("rest")
            rest = report["status_rest"] or {}
        report["deep_hibernate"] = read_cgroup(cid)
        # The state says hibernated as Chromium starts to close; let it finish.
        settled = time.monotonic() + 30
        while (rest.get("hibernated") and time.monotonic() < settled
               and budget_errors("deep_hibernate", report["deep_hibernate"],
                                 budgets["deep_hibernate"])):
            time.sleep(2)
            report["deep_hibernate"] = read_cgroup(cid)
        report["memory_current_mb"] = report["deep_hibernate"]["memory_current_mb"]
        report["hibernated"] = bool(rest.get("hibernated"))
        failures.extend(budget_errors("deep_hibernate", report["deep_hibernate"],
                                      budgets["deep_hibernate"]))
        if not report["hibernated"]:
            failures.append("container did not reach full hibernation")
        if args.agent_token and report["hibernated"]:
            _, wake_ms = mcp_call(args.port, args.agent_token, "view", {"mode": "full"})
            report["wake_ms"] = wake_ms
            report["after_wake"] = read_cgroup(cid)
            wake_limit = budgets["wake"]["p95_ms"]
            if wake_ms > wake_limit:
                failures.append(f"wake_ms={wake_ms} > {wake_limit}")
        report["budget_failures"] = failures
        print(json.dumps(report, indent=2))
        return 1 if failures else 0
    report["cgroup"] = read_cgroup(cid)
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
