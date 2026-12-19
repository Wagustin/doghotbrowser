#!/usr/bin/env python3
"""Measure container RAM (cgroup, docker-stats equiv, anon/file/shmem, swap, PSS) and wake time."""
import json
import pathlib
import subprocess
import sys
import time
import urllib.request


def sh(cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()


def read_cgroup(cid):
    stats = {}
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
    stats["memory_current_mb"] = round(cur / (1024 * 1024), 1)
    stats["working_set_mb"] = round(max(0, cur - inactive) / (1024 * 1024), 1)
    stats["anon_mb"] = round(kv.get("anon", 0) / (1024 * 1024), 1)
    stats["file_mb"] = round(kv.get("file", 0) / (1024 * 1024), 1)
    stats["shmem_mb"] = round(kv.get("shmem", 0) / (1024 * 1024), 1)
    stats["swap_mb"] = round(int(raw_swap) / (1024 * 1024), 1)
    return stats


def read_status(port):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/status", timeout=5) as r:
        return json.loads(r.read().decode())


def mcp_call(port, token, name, args=None):
    body = json.dumps({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": args or {}},
    }).encode()
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}/mcp",
        data=body,
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
    )
    t0 = time.perf_counter()
    with urllib.request.urlopen(req, timeout=30) as r:
        data = json.loads(r.read().decode())
    return data, round((time.perf_counter() - t0) * 1000, 1)


def main():
    if len(sys.argv) < 2:
        print("usage: ram.py <container_name> [port] [agent_token]", file=sys.stderr)
        sys.exit(2)
    name = sys.argv[1]
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 7300
    token = sys.argv[3] if len(sys.argv) > 3 else ""
    cid = sh(["docker", "inspect", "--format", "{{.Id}}", name])
    status = read_status(port)
    report = {
        "container": name,
        "cgroup": read_cgroup(cid),
        "status_memory": status.get("memory"),
        "status_rest": status.get("rest"),
    }
    if token and status.get("rest", {}).get("hibernated"):
        _, wake_ms = mcp_call(port, token, "view", {"mode": "full"})
        report["wake_ms"] = wake_ms
        report["after_wake"] = read_cgroup(cid)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
