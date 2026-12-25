#!/usr/bin/env python3
"""Compare scroll CPU at an explicitly matched web-viewport size."""

import argparse
import json
import hashlib
import os
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

import psutil
from PIL import Image

FIXTURE = "http://127.0.0.1:8123/browser-test.html"
BACKGROUND = (0xF7, 0xF2, 0xE8)


def xdo(display, *args):
    env = os.environ.copy()
    env["DISPLAY"] = display
    return subprocess.run(
        ["xdotool", *map(str, args)],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        check=False,
    )


def tree(proc):
    try:
        return [proc] + proc.children(recursive=True)
    except psutil.Error:
        return []


def cpu_time(proc):
    total = 0.0
    for member in tree(proc):
        try:
            times = member.cpu_times()
            total += times.user + times.system
        except psutil.Error:
            pass
    return total


def wait_for_cpu_quiet(proc, timeout=8.0):
    deadline = time.monotonic() + timeout
    last_time = time.monotonic()
    last_cpu = cpu_time(proc)
    last_rate = 0.0
    while time.monotonic() < deadline:
        time.sleep(0.5)
        now = time.monotonic()
        cpu = cpu_time(proc)
        last_rate = 100 * (cpu - last_cpu) / max(now - last_time, 0.001)
        if last_rate < 1.0:
            return round(last_rate, 2)
        last_time = now
        last_cpu = cpu
    return round(last_rate, 2)


def wait_for_child_count_reached(proc, expected, timeout):
    deadline = time.monotonic() + timeout
    last = 0
    while time.monotonic() < deadline:
        if not proc.is_running():
            raise RuntimeError("browser exited while starting")
        last = max(0, len(tree(proc)) - 1)
        if last >= expected:
            return last
        time.sleep(0.1)
    raise TimeoutError(f"timed out waiting for {expected} startup content processes; last={last}")


def wait_for_child_count(proc, expected, timeout):
    deadline = time.monotonic() + timeout
    stable_since = None
    last = None
    while time.monotonic() < deadline:
        if not proc.is_running():
            raise RuntimeError("browser exited while settling")
        count = max(0, len(tree(proc)) - 1)
        if count == expected:
            if count == last and stable_since is None:
                stable_since = time.monotonic()
            if stable_since is not None and time.monotonic() - stable_since >= 2.0:
                return count
        else:
            stable_since = None
        last = count
        time.sleep(0.25)
    raise TimeoutError(f"timed out waiting for {expected} content processes; last={last}")


def first_window(proc, display):
    for member in tree(proc):
        result = xdo(display, "search", "--onlyvisible", "--pid", member.pid)
        if result.stdout.strip():
            return result.stdout.splitlines()[0]
    return None


def window_geometry(wid, display):
    result = xdo(display, "getwindowgeometry", "--shell", wid).stdout
    values = dict(line.split("=", 1) for line in result.splitlines() if "=" in line)
    return {
        "x": int(values.get("X", "0")),
        "y": int(values.get("Y", "0")),
        "width": int(values.get("WIDTH", "0")),
        "height": int(values.get("HEIGHT", "0")),
    }


def capture_viewport_bbox(display, path):
    subprocess.run(
        ["import", "-window", "root", str(path)],
        env={**os.environ, "DISPLAY": display},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    image = Image.open(path).convert("RGB")
    pixels = image.load()
    min_x, min_y = image.width, image.height
    max_x = max_y = -1
    for y in range(image.height):
        for x in range(image.width):
            r, g, b = pixels[x, y]
            if abs(r - BACKGROUND[0]) <= 2 and abs(g - BACKGROUND[1]) <= 2 and abs(b - BACKGROUND[2]) <= 2:
                min_x = min(min_x, x)
                min_y = min(min_y, y)
                max_x = max(max_x, x)
                max_y = max(max_y, y)
    if max_x < 0:
        return None
    return {
        "x": min_x,
        "y": min_y,
        "width": max_x - min_x + 1,
        "height": max_y - min_y + 1,
    }


def stop(proc):
    try:
        os.killpg(proc.pid, 15)
    except (ProcessLookupError, PermissionError):
        pass
    deadline = time.monotonic() + 2
    while time.monotonic() < deadline and proc.is_running():
        time.sleep(0.05)
    try:
        os.killpg(proc.pid, 9)
    except (ProcessLookupError, PermissionError):
        pass
    try:
        proc.kill()
    except psutil.Error:
        pass


def launch(binary, label, tabs, profile, display):
    env = os.environ.copy()
    env["DISPLAY"] = display
    env["HOME"] = str(profile / "home")
    env["XDG_CONFIG_HOME"] = str(profile / "home/.config")
    env["XDG_DATA_HOME"] = str(profile / "home/.local/share")
    env["ZEN_BROWSER_PROFILE_ROOT"] = str(profile / "profiles")
    if label == "control":
        env["ZEN_MAX_LIVE_BACKGROUND_TABS"] = "1000"
    else:
        env.pop("ZEN_MAX_LIVE_BACKGROUND_TABS", None)
    env["XDG_RUNTIME_DIR"] = os.environ.get("XDG_RUNTIME_DIR", "/run/user/1000")
    (profile / "home").mkdir(parents=True, exist_ok=True)
    args = [str(binary)]
    if tabs > 1:
        args += ["--benchmark-tabs", str(tabs)]
    args.append(FIXTURE)
    return psutil.Process(
        subprocess.Popen(
            args,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        ).pid
    )


def match_viewport(proc, wid, display, target_width, target_height, keep):
    viewport = None
    geometry = None
    for iteration in range(4):
        time.sleep(0.8)
        shot = keep / f"match-{time.time_ns()}.png"
        viewport = capture_viewport_bbox(display, shot)
        geometry = window_geometry(wid, display)
        if viewport is None:
            break
        dw = target_width - viewport["width"]
        dh = target_height - viewport["height"]
        if abs(dw) <= 2 and abs(dh) <= 2:
            break
        xdo(
            display,
            "windowsize",
            wid,
            max(500, geometry["width"] + dw),
            max(350, geometry["height"] + dh),
        )
    try:
        shot.unlink(missing_ok=True)
    except Exception:
        pass
    return viewport, geometry


def one_run(binary, label, tabs, run, display, target):
    profile = Path(tempfile.mkdtemp(prefix=f"zen-scroll-{label}-{tabs}-"))
    keep = profile / "shots"
    keep.mkdir()
    proc = launch(binary, label, tabs, profile, display)
    try:
        deadline = time.monotonic() + 15
        wid = None
        while time.monotonic() < deadline:
            wid = first_window(proc, display)
            if wid:
                break
            time.sleep(0.1)
        if not wid:
            raise RuntimeError("no visible window")
        expected = tabs if label == "control" or os.environ.get("ZEN_SCROLL_EXPECT_ALL_LIVE") else min(tabs, 9)
        if expected < tabs:
            wait_for_child_count_reached(proc, tabs, 45 + tabs * 2)
        observed_content_processes = wait_for_child_count(proc, expected, 45 + tabs * 2)
        # Hibernation and tab creation dirty the session; allow the debounced state save
        # to finish so serialization cannot contaminate the scroll CPU sample.
        time.sleep(6)
        xdo(display, "windowactivate", wid)
        viewport, geometry = match_viewport(proc, wid, display, target[0], target[1], keep)
        if viewport is None:
            raise RuntimeError("controlled fixture viewport was not detected")
        pre_scroll_cpu_percent = wait_for_cpu_quiet(proc)
        xdo(display, "mousemove", viewport["x"] + viewport["width"] // 2, viewport["y"] + viewport["height"] // 2)
        before = cpu_time(proc)
        started = time.perf_counter()
        xdo(display, "click", "--repeat", "20", "--delay", "75", "5")
        xdo(display, "click", "--repeat", "20", "--delay", "75", "4")
        elapsed = max(time.perf_counter() - started, 0.001)
        after = cpu_time(proc)
        return {
            "label": label,
            "tabs": tabs,
            "run": run,
            "target_viewport": list(target),
            "viewport": viewport,
            "window": geometry,
            "observed_content_processes": observed_content_processes,
            "pre_scroll_cpu_percent": pre_scroll_cpu_percent,
            "scroll_seconds": round(elapsed, 3),
            "scroll_cpu_percent": round(100 * (after - before) / elapsed, 2),
        }
    finally:
        stop(proc)
        shutil.rmtree(profile, ignore_errors=True)


def percentile(values, percentile):
    if not values:
        return None
    values = sorted(values)
    index = min(len(values) - 1, max(0, round((percentile / 100) * (len(values) - 1))))
    return values[index]


def aggregate(rows):
    output = []
    keys = sorted({(row["label"], row["tabs"]) for row in rows})
    for label, tabs in keys:
        group = [row for row in rows if row["label"] == label and row["tabs"] == tabs]
        cpu = [row["scroll_cpu_percent"] for row in group]
        areas = [row["viewport"]["width"] * row["viewport"]["height"] for row in group]
        output.append({
            "label": label,
            "tabs": tabs,
            "runs": len(group),
            "scroll_cpu_percent_p50": statistics.median(cpu),
            "scroll_cpu_percent_p95": percentile(cpu, 95),
            "viewport_area_min": min(areas),
            "viewport_area_max": max(areas),
        })
    return output


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--current", default="target/release/zen")
    parser.add_argument("--control", default="/tmp/zen-control-549b/zen-rust-linux-x86_64/zen")
    parser.add_argument("--sizes", default="1,5,20,50")
    parser.add_argument("--labels", default="control,current")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--display", default=":99")
    parser.add_argument("--width", type=int, default=800)
    parser.add_argument("--height", type=int, default=600)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    rows = []
    sizes = [int(value) for value in args.sizes.split(",") if value]
    labels = [value for value in args.labels.split(",") if value]
    for label, binary in [("control", Path(args.control)), ("current", Path(args.current))]:
        if label not in labels:
            continue
        for tabs in sizes:
            for run in range(1, args.runs + 1):
                print(f"{label} tabs={tabs} run={run}", flush=True)
                try:
                    rows.append(one_run(binary, label, tabs, run, args.display, (args.width, args.height)))
                except Exception as error:
                    print(f"{label} tabs={tabs} run={run} ERROR {error}", flush=True)
    payload = {
        "fixture": FIXTURE,
        "current_sha256": hashlib.sha256(Path(args.current).read_bytes()).hexdigest(),
        "control_sha256": hashlib.sha256(Path(args.control).read_bytes()).hexdigest(),
        "display": args.display,
        "method": "viewport bounding box of controlled fixture background matched to the same pixel size after process-settle/state-save cooldown and before wheel scrolling; CPU is process-tree user+system time in percent of one core",
        "rows": rows,
        "aggregate": aggregate(rows),
    }
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(payload, indent=2) + "\n")
    print(output)


if __name__ == "__main__":
    main()
