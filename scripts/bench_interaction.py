#!/usr/bin/env python3
"""Controlled reload interaction-latency benchmark; writes raw JSON."""

import argparse
import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures"
RUST_BIN = Path(os.environ.get("ZEN_RUST_BIN", ROOT / "target" / "release" / "zen"))
UPSTREAM_BIN = Path(os.environ.get("ZEN_UPSTREAM_BIN", "/tmp/zen-upstream-browser/zen/zen"))


def serve_fixtures():
    class Handler(SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=str(FIXTURES), **kwargs)

        def do_GET(self):
            if self.path.startswith("/fcp"):
                self.server.paint_at = time.perf_counter()
                self.server.paint_event.set()
                self.send_response(204)
                self.end_headers()
                return
            super().do_GET()

        def log_message(self, *_args):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.paint_event = threading.Event()
    server.paint_at = None
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{server.server_port}/browser-test.html"


def launch(kind, profile, url, tabs, display):
    env = os.environ.copy()
    env["DISPLAY"] = display
    if kind == "rust":
        env["ZEN_BROWSER_PROFILE_ROOT"] = str(profile)
        args = [str(RUST_BIN)]
        if tabs > 1:
            args += ["--benchmark-tabs", str(tabs)]
        args.append(url)
    else:
        args = [str(UPSTREAM_BIN), "-no-remote", "-profile", str(profile)]
        args += [url] * tabs
    return subprocess.Popen(args, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)


def stop(proc):
    try:
        os.killpg(proc.pid, 15)
    except ProcessLookupError:
        return
    try:
        proc.wait(timeout=4)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, 9)
        except ProcessLookupError:
            pass
        proc.wait(timeout=4)


def first_window(pid, display):
    env = os.environ.copy()
    env["DISPLAY"] = display
    proc = psutil.Process(pid)
    for member in [proc, *proc.children(recursive=True)]:
        result = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(member.pid)],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        if result.stdout.strip():
            return result.stdout.splitlines()[0]
    return None


def run_case(kind, url, tabs, display):
    base = Path(tempfile.mkdtemp(prefix=f"zen-interact-{kind}-"))
    profile = base / "profile"
    profile.mkdir(parents=True)
    proc = launch(kind, profile, url, tabs, display)
    try:
        deadline = time.monotonic() + 20
        wid = None
        while time.monotonic() < deadline and wid is None:
            if proc.poll() is not None:
                raise RuntimeError(f"{kind} exited before a visible window")
            wid = first_window(proc.pid, display)
            time.sleep(0.05)
        if wid is None:
            raise TimeoutError("no visible window")
        time.sleep(4)
        env = os.environ.copy()
        env["DISPLAY"] = display
        subprocess.run(["xdotool", "windowactivate", wid], env=env, stderr=subprocess.DEVNULL)
        time.sleep(0.2)
        server = run_case.server
        server.paint_event.clear()
        server.paint_at = None
        started = time.perf_counter()
        subprocess.run(["xdotool", "key", "ctrl+r"], env=env, stderr=subprocess.DEVNULL)
        if not server.paint_event.wait(8):
            raise TimeoutError("reload render beacon did not arrive")
        latency_ms = (server.paint_at - started) * 1000
        return {"kind": kind, "tabs": tabs, "reload_input_to_render_beacon_ms": round(latency_ms, 1)}
    finally:
        stop(proc)
        shutil.rmtree(base, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--display", default=":99")
    parser.add_argument("--sizes", default="1,5,20,50")
    parser.add_argument("--kinds", default="rust,upstream")
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    server, url = serve_fixtures()
    run_case.server = server
    rows = []
    try:
        for kind in args.kinds.split(","):
            for tabs in [int(value) for value in args.sizes.split(",") if value]:
                print(f"{kind} tabs={tabs}", flush=True)
                try:
                    row = run_case(kind, url, tabs, args.display)
                except Exception as error:
                    row = {"kind": kind, "tabs": tabs, "error": str(error)}
                rows.append(row)
                print(row, flush=True)
    finally:
        server.shutdown()
    payload = {
        "schema": 1,
        "fixture": "fixtures/browser-test.html over loopback HTTP",
        "method": "externally timed Ctrl+R keypress to the controlled fixture double-requestAnimationFrame beacon; includes key delivery, reload and rendering, not just input dispatch",
        "display": args.display,
        "rust_binary": str(RUST_BIN),
        "upstream_binary": str(UPSTREAM_BIN),
        "runs": rows,
    }
    Path(args.output).write_text(json.dumps(payload, indent=2) + "\n")


if __name__ == "__main__":
    main()
