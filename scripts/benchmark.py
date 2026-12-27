#!/usr/bin/env python3
"""Linux benchmark harness for Zen-Rust and upstream Zen.

Measures externally observable startup, controlled-loopback render beacons,
resident memory, process count, startup/load CPU, idle CPU and real-wheel scroll CPU.
The beacon is not spec-compliant browser-internal FCP.
"""

import argparse
import json
import os
import shutil
import signal
import statistics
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


def tree(proc):
    try:
        return [proc] + proc.children(recursive=True)
    except psutil.Error:
        return []


def tree_stats(proc):
    members = tree(proc)
    rss = 0
    pss = 0
    fds = 0
    cpu = 0.0
    for member in members:
        try:
            rss += member.memory_info().rss
            try:
                pss += member.memory_full_info().pss
            except (psutil.Error, PermissionError):
                pass
            try:
                fds += member.num_fds()
            except (psutil.Error, PermissionError):
                pass
            times = member.cpu_times()
            cpu += times.user + times.system
        except psutil.Error:
            pass
    return rss, cpu, len(members), pss, fds


def start_peak_sampler(proc, interval=0.05):
    stop_event = threading.Event()
    peak = {"rss": 0, "pss": 0, "fds": 0, "processes": 0}

    def sample():
        while not stop_event.is_set():
            rss, _cpu, processes, pss, fds = tree_stats(proc)
            peak["rss"] = max(peak["rss"], rss)
            peak["pss"] = max(peak["pss"], pss)
            peak["fds"] = max(peak["fds"], fds)
            peak["processes"] = max(peak["processes"], processes)
            stop_event.wait(interval)

    thread = threading.Thread(target=sample, daemon=True)
    thread.start()
    return stop_event, peak, thread


def window_visible(proc):
    for member in tree(proc):
        result = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(member.pid)],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        if result.stdout.strip():
            return True
    return False


def first_window_id(proc):
    for member in tree(proc):
        result = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(member.pid)],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        wid = result.stdout.splitlines()[0] if result.stdout.strip() else None
        if wid:
            return wid
    return None


def launch(kind, profile, url, tabs):
    env = os.environ.copy()
    env.setdefault("DISPLAY", ":0")
    if kind == "rust":
        env["ZEN_BROWSER_PROFILE_ROOT"] = str(profile)
        args = [str(RUST_BIN)]
        if tabs > 1:
            args += ["--benchmark-tabs", str(tabs)]
        args.append(url)
    else:
        args = [str(UPSTREAM_BIN), "-no-remote", "-profile", str(profile)]
        args += [url] * tabs
        env["MOZ_DISABLE_CONTENT_SANDBOX"] = env.get("MOZ_DISABLE_CONTENT_SANDBOX", "0")
    return subprocess.Popen(
        args,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def stop(proc):
    # Benchmark children are intentionally session leaders so the whole browser
    # process group can be cleaned even when multiprocess children outlive or
    # detach from their original parent during a failed/interrupted run.
    try:
        pgid = os.getpgid(proc.pid)
    except (ProcessLookupError, PermissionError, psutil.Error):
        pgid = None
    if pgid is not None:
        try:
            os.killpg(pgid, signal.SIGTERM)
        except (ProcessLookupError, PermissionError):
            pass
    for member in tree(proc):
        try:
            member.terminate()
        except psutil.Error:
            pass
    deadline = time.monotonic() + 4
    while time.monotonic() < deadline and proc.is_running():
        time.sleep(0.05)
    if pgid is not None:
        try:
            os.killpg(pgid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
    for member in tree(proc):
        try:
            member.kill()
        except psutil.Error:
            pass
    try:
        proc.wait(timeout=1)
    except (psutil.Error, psutil.TimeoutExpired):
        pass


def one_run(kind, url, tabs=1, reuse_profile=None):
    base = Path(tempfile.mkdtemp(prefix=f"zen-bench-{kind}-"))
    profile = reuse_profile or base / "profile"
    profile.mkdir(parents=True, exist_ok=True)
    started = time.perf_counter()
    server_ref = getattr(launch, "fixture_server", None)
    if server_ref is not None:
        server_ref.paint_event.clear()
        server_ref.paint_at = None
    proc = psutil.Process(launch(kind, profile, url, tabs).pid)
    peak_stop, peak, peak_thread = start_peak_sampler(proc)
    visible_ms = None
    deadline = time.perf_counter() + 25
    while time.perf_counter() < deadline:
        if not proc.is_running():
            raise RuntimeError(f"{kind} exited before a visible window")
        if window_visible(proc):
            visible_ms = (time.perf_counter() - started) * 1000
            break
        time.sleep(0.025)
    if visible_ms is None:
        stop(proc)
        raise RuntimeError(f"{kind} produced no visible window")
    # The first visible window is not a load-completion signal: with 50 tabs the
    # remaining content processes can still be starting. Wait for a short quiet
    # period before calling the next sample “idle”, while keeping a bounded cap so
    # a genuinely busy browser is measured rather than hidden.
    idle_started = time.perf_counter()
    min_settle = 4.0
    max_settle = min(25.0, 8.0 + tabs * 0.25)
    _, quiet_cpu_before, _, _, _ = tree_stats(proc)
    quiet_samples = 0
    while time.perf_counter() - idle_started < max_settle:
        time.sleep(0.5)
        _, quiet_cpu_after, _, _, _ = tree_stats(proc)
        quiet_elapsed = 0.5
        quiet_percent = 100 * (quiet_cpu_after - quiet_cpu_before) / quiet_elapsed
        quiet_cpu_before = quiet_cpu_after
        if quiet_percent < 2.0:
            quiet_samples += 1
            if time.perf_counter() - idle_started >= min_settle and quiet_samples >= 4:
                break
        else:
            quiet_samples = 0
    rss_before, cpu_before, process_count_before, pss_before, fds_before = tree_stats(proc)
    load_elapsed = time.perf_counter() - started
    sample_start = time.perf_counter()
    time.sleep(3)
    rss_after, cpu_after, process_count_after, pss_after, fds_after = tree_stats(proc)
    elapsed = max(time.perf_counter() - sample_start, 0.001)
    cpu_percent = 100 * (cpu_after - cpu_before) / elapsed
    scroll_cpu_percent = None
    wid = first_window_id(proc)
    if wid:
        subprocess.run(["xdotool", "windowactivate", wid], stderr=subprocess.DEVNULL)
        geometry = subprocess.run(
            ["xdotool", "getwindowgeometry", "--shell", wid],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        ).stdout
        values = dict(
            line.split("=", 1) for line in geometry.splitlines() if "=" in line
        )
        try:
            center_x = int(values.get("X", "100")) + int(values.get("WIDTH", "800")) // 2
            center_y = int(values.get("Y", "100")) + int(values.get("HEIGHT", "600")) // 2
            subprocess.run(["xdotool", "mousemove", str(center_x), str(center_y)], stderr=subprocess.DEVNULL)
            _, scroll_cpu_before, _, _, _ = tree_stats(proc)
            scroll_start = time.perf_counter()
            subprocess.run(["xdotool", "click", "--repeat", "20", "--delay", "75", "5"], stderr=subprocess.DEVNULL)
            subprocess.run(["xdotool", "click", "--repeat", "20", "--delay", "75", "4"], stderr=subprocess.DEVNULL)
            _, scroll_cpu_after, _, _, _ = tree_stats(proc)
            scroll_elapsed = max(time.perf_counter() - scroll_start, 0.001)
            scroll_cpu_percent = 100 * (scroll_cpu_after - scroll_cpu_before) / scroll_elapsed
        except (ValueError, OSError):
            pass
    peak_stop.set()
    peak_thread.join(timeout=1)
    stop(proc)
    paint_ms = None
    if server_ref is not None and server_ref.paint_event.is_set() and server_ref.paint_at is not None:
        paint_ms = (server_ref.paint_at - started) * 1000
    result = {
        "startup_ms": round(visible_ms, 1),
        "first_render_beacon_ms": round(paint_ms, 1) if paint_ms is not None else None,
        "rss_mib": round(max(rss_before, rss_after) / 1024 / 1024, 1),
        "pss_mib": round(max(pss_before, pss_after) / 1024 / 1024, 1),
        "peak_rss_mib": round(peak["rss"] / 1024 / 1024, 1),
        "peak_pss_mib": round(peak["pss"] / 1024 / 1024, 1),
        "fd_count": max(fds_before, fds_after),
        "peak_fd_count": peak["fds"],
        "idle_cpu_percent": round(cpu_percent, 2),
        "process_count": max(process_count_before, process_count_after),
        "startup_load_cpu_percent": round(100 * cpu_before / max(load_elapsed, 0.001), 2),
        "scroll_cpu_percent": round(scroll_cpu_percent, 2) if scroll_cpu_percent is not None else None,
        "profile": str(profile),
    }
    if reuse_profile is None:
        shutil.rmtree(base, ignore_errors=True)
    return result


def aggregate(rows, key):
    successful = [row for row in rows if not row.get("error")]
    failed = [row.get("error", "unknown error") for row in rows if row.get("error")]
    values = [row[key] for row in successful if row.get(key) is not None]
    if not values:
        return {"median": None, "p95": None, "variance": None, "min": None, "max": None, "runs": [], "failed_runs": failed}
    ordered = sorted(values)
    p95_index = max(0, min(len(ordered) - 1, int((0.95 * len(ordered) + 0.999999)) - 1))
    return {
        "median": statistics.median(values),
        "p95": ordered[p95_index],
        "variance": statistics.variance(values) if len(values) > 1 else 0.0,
        "min": min(values),
        "max": max(values),
        "runs": values,
        "failed_runs": failed,
    }


def benchmark_kind(kind, url, runs):
    startup_rows = []
    memory_rows = []
    for index in range(runs):
        base = Path(tempfile.mkdtemp(prefix=f"zen-bench-profile-{kind}-"))
        profile = base / "profile"
        cold = one_run(kind, url, 1, profile)
        warm = one_run(kind, url, 1, profile)
        startup_rows.append({"cold": cold, "warm": warm})
        shutil.rmtree(base, ignore_errors=True)
        print(f"{kind} startup pair {index + 1}/{runs}: cold={cold['startup_ms']}ms warm={warm['startup_ms']}ms")
    for tabs in (1, 10, 50):
        rows = []
        for index in range(runs):
            try:
                row = one_run(kind, url, tabs)
                rows.append(row)
                print(f"{kind} tabs={tabs} run {index + 1}/{runs}: rss={row['rss_mib']}MiB cpu={row['idle_cpu_percent']}%")
            except Exception as error:
                rows.append({"error": str(error), "rss_mib": 0.0, "idle_cpu_percent": 0.0, "startup_ms": 0.0})
                print(f"{kind} tabs={tabs} run {index + 1}/{runs}: ERROR {error}")
        memory_rows.append({"tabs": tabs, "rows": rows})
    return {"startup": startup_rows, "memory": memory_rows}


def summarize(data):
    out = {}
    for kind, result in data.items():
        cold = [row["cold"] for row in result["startup"]]
        warm = [row["warm"] for row in result["startup"]]
        out[kind] = {
            "cold_startup_ms": aggregate(cold, "startup_ms"),
            "warm_startup_ms": aggregate(warm, "startup_ms"),
            "cold_first_render_beacon_ms": aggregate(cold, "first_render_beacon_ms"),
            "warm_first_render_beacon_ms": aggregate(warm, "first_render_beacon_ms"),
            "memory": [
                {
                    "tabs": group["tabs"],
                    "rss_mib": aggregate(group["rows"], "rss_mib"),
                    "pss_mib": aggregate(group["rows"], "pss_mib"),
                    "peak_rss_mib": aggregate(group["rows"], "peak_rss_mib"),
                    "peak_pss_mib": aggregate(group["rows"], "peak_pss_mib"),
                    "fd_count": aggregate(group["rows"], "fd_count"),
                    "peak_fd_count": aggregate(group["rows"], "peak_fd_count"),
                    "idle_cpu_percent": aggregate(group["rows"], "idle_cpu_percent"),
                    "process_count": aggregate(group["rows"], "process_count"),
                    "startup_load_cpu_percent": aggregate(group["rows"], "startup_load_cpu_percent"),
                    "scroll_cpu_percent": aggregate(group["rows"], "scroll_cpu_percent"),
                }
                for group in result["memory"]
            ],
        }
    return out


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--output", default="benchmark-results.json")
    parser.add_argument("--kinds", default="rust,upstream")
    args = parser.parse_args()
    if not RUST_BIN.exists():
        raise SystemExit(f"missing release binary: {RUST_BIN}")
    kinds = args.kinds.split(",")
    if "upstream" in kinds and not UPSTREAM_BIN.exists():
        raise SystemExit(f"missing upstream binary: {UPSTREAM_BIN}")
    server, url = serve_fixtures()
    launch.fixture_server = server
    data = {}
    try:
        for kind in kinds:
            data[kind] = benchmark_kind(kind, url, args.runs)
    finally:
        server.shutdown()
    output = {
        "schema": 1,
        "machine": {
            "platform": os.uname().sysname,
            "release": os.uname().release,
            "machine": os.uname().machine,
            "cpus": psutil.cpu_count(),
        },
        "method": "3 externally timed process launches by default; p95 uses the nearest-rank of the small sample and failed runs are excluded from aggregates but reported separately; first render is a double-requestAnimationFrame beacon from the controlled page, not spec-compliant FCP; RSS/PSS sum the whole child process tree, with peak RSS/PSS sampled at 50 ms intervals during the run; idle CPU is a 3 second /proc CPU-time delta after a bounded sustained-quiet settle (minimum 4 seconds and four consecutive sub-2% half-second samples when reached before the cap; not raw load CPU)",
        "fixture": "fixtures/browser-test.html over local loopback HTTP",
        "sizes": {
            "rust_binary_mib": round(RUST_BIN.stat().st_size / 1024 / 1024, 1) if RUST_BIN.exists() else None,
            "upstream_install_mib": round(sum(path.stat().st_size for path in UPSTREAM_BIN.resolve().parent.rglob("*") if path.is_file()) / 1024 / 1024, 1) if UPSTREAM_BIN.exists() else None,
        },
        "raw": data,
        "summary": summarize(data),
    }
    Path(args.output).write_text(json.dumps(output, indent=2) + "\n")
    print(json.dumps(output["summary"], indent=2))


if __name__ == "__main__":
    main()
