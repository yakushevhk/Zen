#!/usr/bin/env python3
"""Controlled Linux GUI hibernation benchmark; writes raw JSON."""

import argparse
import json
import hashlib
import os
import shutil
import signal
import subprocess
import threading
import time
from pathlib import Path

import psutil

FIXTURE = "http://127.0.0.1:8123/browser-test.html"
ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target" / "release" / "zen"


def tree(proc):
    try:
        return [proc, *proc.children(recursive=True)]
    except psutil.Error:
        return []


def snapshot(proc):
    processes = tree(proc)
    rss = pss = fds = threads = 0
    cpus = 0.0
    for item in processes:
        try:
            rss += item.memory_info().rss
            try:
                pss += item.memory_full_info().pss
            except (psutil.Error, PermissionError):
                pass
            try:
                fds += item.num_fds()
            except (psutil.Error, PermissionError):
                pass
            threads += item.num_threads()
            times = item.cpu_times()
            cpus += times.user + times.system
        except psutil.Error:
            pass
    return {
        "processes": len(processes),
        "content_processes": max(0, len(processes) - 1),
        "rss_kib": rss // 1024,
        "pss_kib": pss // 1024,
        "fds": fds,
        "threads": threads,
        "cpu_seconds": cpus,
    }


def start_peak_sampler(proc, interval=0.1):
    stop_event = threading.Event()
    peak = {"rss_kib": 0, "pss_kib": 0}

    def sample():
        while not stop_event.is_set():
            current = snapshot(proc)
            peak["rss_kib"] = max(peak["rss_kib"], current["rss_kib"])
            peak["pss_kib"] = max(peak["pss_kib"], current["pss_kib"])
            stop_event.wait(interval)

    thread = threading.Thread(target=sample, daemon=True)
    thread.start()
    return stop_event, peak, thread


def wait_for_child_count(proc, expected, timeout):
    deadline = time.monotonic() + timeout
    stable_since = None
    last = None
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"browser exited early with {proc.returncode}")
        count = max(0, len(tree(proc)) - 1)
        if count == expected:
            if count == last and stable_since is None:
                stable_since = time.monotonic()
            if stable_since is not None and time.monotonic() - stable_since >= 2.0:
                return count
        else:
            stable_since = None
        last = count
        time.sleep(0.5)
    raise TimeoutError(f"timed out waiting for {expected} content processes; last={last}")


def wait_for_child_count_reached(proc, expected, timeout):
    deadline = time.monotonic() + timeout
    last = 0
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"browser exited early with {proc.returncode}")
        last = max(0, len(tree(proc)) - 1)
        if last >= expected:
            return last
        time.sleep(0.1)
    raise TimeoutError(f"timed out waiting for {expected} startup content processes; last={last}")


def stop_process(proc):
    if proc.poll() is not None:
        return
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait(timeout=5)


def read_events(path):
    events = []
    if not path.exists():
        return events
    for line in path.read_text().splitlines():
        try:
            events.append(json.loads(line))
        except json.JSONDecodeError:
            pass
    return events


def run_case(binary, size, mode, run_index, display, keep):
    mode_dir = f"{mode}-{size}-run{run_index}"
    home = keep / mode_dir / "home"
    shutil.rmtree(home.parent, ignore_errors=True)
    home.mkdir(parents=True)
    events_path = keep / mode_dir / "events.jsonl"
    log_path = keep / mode_dir / "browser.log"
    env = os.environ.copy()
    env.update(
        {
            "DISPLAY": display,
            "XDG_RUNTIME_DIR": "/run/user/1000",
            "HOME": str(home),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "ZEN_BENCHMARK_EVENTS": str(events_path),
        }
    )
    # Automatic hibernation is an explicit opt-in since the P0 correctness review;
    # the benchmark exercises the opted-in policy through the test override.
    if mode == "live-control":
        env["ZEN_MAX_LIVE_BACKGROUND_TABS"] = "1000"
        env.pop("ZEN_HIBERNATE_INACTIVE", None)
    else:
        env.pop("ZEN_MAX_LIVE_BACKGROUND_TABS", None)
        env["ZEN_HIBERNATE_INACTIVE"] = "1"

    with log_path.open("w") as log:
        proc = psutil.Popen(
            [str(binary), "--benchmark-tabs", str(size), FIXTURE],
            stdout=log,
            stderr=subprocess.STDOUT,
            env=env,
            start_new_session=True,
        )
    started = time.monotonic()
    peak_stop, peak, peak_thread = start_peak_sampler(proc)
    try:
        expected = size if mode == "live-control" else min(size, 9)
        if mode == "hibernated" and expected < size:
            wait_for_child_count_reached(proc, size, 45 + size * 2)
        children = wait_for_child_count(proc, expected, 45 + size * 2)
        settled_at = time.monotonic()
        time.sleep(3.0)
        before = snapshot(proc)
        cpu_start = time.monotonic()
        time.sleep(3.0)
        after = snapshot(proc)
        cpu_elapsed = time.monotonic() - cpu_start
        cpu_percent = (after["cpu_seconds"] - before["cpu_seconds"]) / cpu_elapsed * 100.0

        restore_ms = None
        if mode == "hibernated" and size > 9:
            xdotool_env = os.environ.copy()
            xdotool_env["DISPLAY"] = display
            subprocess.run(
                ["xdotool", "mousemove", "125", "280", "click", "1"],
                env=xdotool_env,
                check=False,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            deadline = time.monotonic() + 8
            events = []
            while time.monotonic() < deadline:
                events = read_events(events_path)
                if any(event["event"] == "restore_complete" for event in events):
                    break
                time.sleep(0.1)
            clicks = [event["ms"] for event in events if event["event"] == "restore_click"]
            completes = [
                event["ms"] for event in events if event["event"] == "restore_complete"
            ]
            if clicks and completes:
                restore_ms = completes[-1] - clicks[-1]

        result = {
            "size": size,
            "mode": mode,
            "hibernation": "opt-in" if mode == "hibernated" else "disabled-genuinely-live-baseline",
            "run": run_index,
            "expected_content_processes": expected,
            "observed_content_processes": children,
            "lifecycle_at_measurement": {
                "loaded": 1,
                "background": max(0, children - 1),
                "suspended": max(0, size - children),
            },
            "startup_to_settled_seconds": round(settled_at - started, 3),
            "idle_cpu_percent_one_core_units": round(cpu_percent, 2),
            "restore_latency_ms": restore_ms,
            **{key: after[key] for key in ("processes", "content_processes", "rss_kib", "pss_kib", "fds", "threads")},
            "peak_rss_kib": peak["rss_kib"],
            "peak_pss_kib": peak["pss_kib"],
        }
        return result
    finally:
        peak_stop.set()
        peak_thread.join(timeout=1)
        stop_process(proc)


def percentile(values, percentile_rank):
    if not values:
        return None
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, round((percentile_rank / 100) * (len(ordered) - 1))))
    return ordered[index]


def aggregate(runs):
    groups = {}
    for run in runs:
        groups.setdefault((run["size"], run["mode"]), []).append(run)
    rows = []
    for (size, mode), items in sorted(groups.items()):
        row = {"size": size, "mode": mode, "runs": len(items)}
        for key in (
            "startup_to_settled_seconds",
            "idle_cpu_percent_one_core_units",
            "rss_kib",
            "pss_kib",
            "peak_rss_kib",
            "peak_pss_kib",
            "processes",
            "content_processes",
            "fds",
            "threads",
        ):
            values = [item[key] for item in items if item.get(key) is not None]
            row[f"{key}_p50"] = percentile(values, 50)
            row[f"{key}_p95"] = percentile(values, 95)
        latencies = [item["restore_latency_ms"] for item in items if item.get("restore_latency_ms") is not None]
        row["restore_latency_ms_p50"] = percentile(latencies, 50)
        row["restore_latency_ms_p95"] = percentile(latencies, 95)
        rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--display", default=":99")
    parser.add_argument("--sizes", default="1,5,20,50,100")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--output", required=True)
    parser.add_argument("--keep", default="/tmp/zen-hibernation-benchmark")
    parser.add_argument("--binary", default=str(BINARY))
    args = parser.parse_args()

    binary = Path(args.binary)
    if not binary.exists():
        raise SystemExit(f"missing release binary: {binary}")
    keep = Path(args.keep)
    keep.mkdir(parents=True, exist_ok=True)
    sizes = [int(value) for value in args.sizes.split(",") if value]
    runs = []
    for size in sizes:
        for run_index in range(1, args.runs + 1):
            print(f"hibernated size={size} run={run_index}", flush=True)
            try:
                runs.append(run_case(binary, size, "hibernated", run_index, args.display, keep))
            except Exception as error:
                print(f"hibernated size={size} run={run_index} ERROR {error}", flush=True)
    for run_index in range(1, args.runs + 1):
        print(f"live-control size=50 run={run_index}", flush=True)
        try:
            runs.append(run_case(binary, 50, "live-control", run_index, args.display, keep))
        except Exception as error:
            print(f"live-control size=50 run={run_index} ERROR {error}", flush=True)

    payload = {
        "fixture": FIXTURE,
        "binary": str(binary),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "display": args.display,
        "viewport": "1280x820 application default on 1280x900 Xvfb",
        "runs": runs,
        "aggregate": aggregate(runs),
    }
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(payload, indent=2) + "\n")
    print(output)


if __name__ == "__main__":
    main()
