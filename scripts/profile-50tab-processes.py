#!/usr/bin/env python3
"""Per-process memory/CPU profile for 50 controlled loopback tabs.

Launches the exact candidate release binary (and optionally upstream Zen) with
50 fixture tabs inside a user+network namespace, samples every process in the
tree with psutil and writes a raw JSON profile: per-process RSS/PSS/CPU/threads
grouped by role. This complements scripts/benchmark.py, which reports
tree-level medians, with the per-process breakdown the owner asked for.
"""

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures"
CANDIDATE = ROOT / "target" / "release" / "zen"
UPSTREAM = Path(os.environ.get("ZEN_UPSTREAM_BIN", "/home/ubuntu/zen-upstream/stable-1.28b/zen/zen"))


def serve_fixtures():
    class Handler(SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=str(FIXTURES), **kwargs)

        def log_message(self, *_args):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    import threading

    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{server.server_port}/browser-test.html"


def stop_tree(proc):
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except (ProcessLookupError, PermissionError):
        pass
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        try:
            if proc.poll() is not None:
                return
        except Exception:
            return
        time.sleep(0.1)


def role_of(cmdline):
    text = " ".join(cmdline)
    if "--content-process" in text:
        return "content"
    for marker in ("Web Content", "WebExtensions", "Privileged Content", "RDD", "Socket", "Utility"):
        if marker in text:
            return "upstream-helper"
    return "main"


def sample_tree(root_pid):
    try:
        root = psutil.Process(root_pid)
        members = [root] + root.children(recursive=True)
    except psutil.Error:
        return []
    rows = []
    for member in members:
        try:
            with member.oneshot():
                cmdline = member.cmdline()
                try:
                    full = member.memory_full_info()
                    pss = full.pss
                except (psutil.Error, PermissionError, AttributeError):
                    pss = 0
                rows.append(
                    {
                        "pid": member.pid,
                        "role": role_of(cmdline),
                        "rss_mib": round(member.memory_info().rss / 1024 / 1024, 1),
                        "pss_mib": round(pss / 1024 / 1024, 1),
                        "threads": member.num_threads(),
                        "fds": member.num_fds() if hasattr(member, "num_fds") else None,
                        "cpu_percent": member.cpu_percent(interval=None),
                        "cmdline_head": cmdline[0] if cmdline else "",
                    }
                )
        except psutil.Error:
            continue
    return rows


def aggregate(rows):
    out = {}
    for row in rows:
        group = out.setdefault(row["role"], {"count": 0, "rss_mib": 0.0, "pss_mib": 0.0, "threads": 0, "max_rss_mib": 0.0})
        group["count"] += 1
        group["rss_mib"] = round(group["rss_mib"] + row["rss_mib"], 1)
        group["pss_mib"] = round(group["pss_mib"] + row["pss_mib"], 1)
        group["threads"] += row["threads"]
        group["max_rss_mib"] = max(group["max_rss_mib"], row["rss_mib"])
    return out


def profile_kind(kind, binary, url, display, settle=25.0):
    base = Path(tempfile.mkdtemp(prefix=f"zen-prof-{kind}-"))
    profile = base / "profile"
    env = os.environ.copy()
    env["DISPLAY"] = display
    argv = [str(binary)]
    if kind == "candidate":
        env["ZEN_BROWSER_PROFILE_ROOT"] = str(profile)
        argv += ["--benchmark-tabs", "50", url]
    else:
        argv += ["-no-remote", "-profile", str(profile)] + [url] * 50
    proc = subprocess.Popen(argv, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    rows = []
    try:
        deadline = time.monotonic() + settle
        psutil_proc = psutil.Process(proc.pid)
        for member in [psutil_proc] + psutil_proc.children(recursive=True):
            try:
                member.cpu_percent(interval=None)
            except psutil.Error:
                pass
        while time.monotonic() < deadline:
            time.sleep(1.0)
            rows = sample_tree(proc.pid)
        time.sleep(2.0)
        rows = sample_tree(proc.pid)
        return {
            "kind": kind,
            "processes": rows,
            "by_role": aggregate(rows),
            "totals": {
                "count": len(rows),
                "rss_mib": round(sum(r["rss_mib"] for r in rows), 1),
                "pss_mib": round(sum(r["pss_mib"] for r in rows), 1),
                "threads": sum(r["threads"] for r in rows),
            },
        }
    finally:
        stop_tree(proc)
        shutil.rmtree(base, ignore_errors=True)


def inside(args):
    display = ":252"
    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    run_env = os.environ.copy()
    try:
        subprocess.run(["ip", "link", "set", "lo", "up"], timeout=5, capture_output=True)
    except Exception:
        pass
    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1600x1000x24"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(0.5)
    server, url = serve_fixtures()
    results = []
    try:
        results.append(profile_kind("candidate", CANDIDATE, url, display))
        if not args.skip_upstream and UPSTREAM.exists():
            results.append(profile_kind("upstream", UPSTREAM, url, display, settle=35.0))
        report = {
            "schema": 1,
            "method": "user+network namespace loopback only; psutil per-process memory_full_info after settle; 50 fixture tabs",
            "settle_seconds": 25.0,
            "results": results,
        }
        out = out_dir / "process-profile-50tab.json"
        out.write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({r["kind"]: r["totals"] for r in results}))
        return 0
    finally:
        server.shutdown()
        if xvfb.poll() is None:
            xvfb.terminate()
            try:
                xvfb.wait(timeout=3)
            except subprocess.TimeoutExpired:
                xvfb.kill()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--inside", action="store_true")
    parser.add_argument("--skip-upstream", action="store_true")
    parser.add_argument("--output-dir", default="target/process-profile")
    args = parser.parse_args()
    if args.inside:
        return inside(args)
    cmd = ["unshare", "-Urn", sys.executable, str(Path(__file__).resolve()), "--inside", "--output-dir", args.output_dir]
    if args.skip_upstream:
        cmd.append("--skip-upstream")
    return subprocess.call(cmd, cwd=ROOT)


if __name__ == "__main__":
    raise SystemExit(main())
