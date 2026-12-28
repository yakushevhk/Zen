#!/usr/bin/env python3
"""Controlled interactive Glance evidence on loopback only.

Re-enters itself inside a user+network namespace, drives the exact release
binary through real X11 input with xdotool and verifies with window captures
that the Glance preview accepts mouse clicks, keyboard typing, wheel scroll
and in-preview link navigation.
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
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures"
CANDIDATE = ROOT / "target" / "release" / "zen"
HOST_URL = "http://127.0.0.1:8123/glance-host.html"
WIDTH = 1200
HEIGHT = 820
# Mirrors glance_overlay_size and render_glance layout math in crates/zen-ui/src/lib.rs.
GLANCE_W = 960.0
GLANCE_H = HEIGHT * 0.72
ORIGIN_X = (WIDTH - GLANCE_W) / 2.0
ORIGIN_Y = max(12.0, (HEIGHT - GLANCE_H - 44.0) / 2.0)
CONTENT_X = ORIGIN_X
CONTENT_Y = ORIGIN_Y + 44.0


def run(args, env=None, timeout=10):
    return subprocess.run(
        args,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        timeout=timeout,
    )


def xdo(args, display):
    env = os.environ.copy()
    env["DISPLAY"] = display
    try:
        return run(["xdotool", *args], env=env)
    except subprocess.TimeoutExpired:
        return subprocess.CompletedProcess(args, 1, "", "timeout")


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


def window_for_pid(pid, display, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = xdo(["search", "--onlyvisible", "--pid", str(pid)], display)
        for wid in result.stdout.splitlines():
            xprop = run(
                ["xprop", "-id", wid, "_NET_WM_PID"],
                env={**os.environ, "DISPLAY": display},
            )
            if xprop.stdout.rsplit("=", 1)[-1].strip() == str(pid):
                return wid
        time.sleep(0.15)
    return None


def capture_window(wid, display, path):
    env = os.environ.copy()
    env["DISPLAY"] = display
    run(["import", "-window", wid, str(path)], env=env)
    return path.exists() and path.stat().st_size > 1000


def region_stats(path, box):
    image = Image.open(path).convert("RGB").crop(box)
    pixels = list(image.getdata())
    count = len(pixels)
    dark = sum(1 for r, g, b in pixels if r + g + b < 240)
    mean = tuple(sum(p[i] for p in pixels) / count for i in range(3))
    return {"dark_pixels": dark, "mean_rgb": [round(v, 1) for v in mean]}


def diff_fraction(before, after, box):
    a = Image.open(before).convert("RGB").crop(box)
    b = Image.open(after).convert("RGB").crop(box)
    if a.size != b.size:
        return 1.0
    pa = list(a.getdata())
    pb = list(b.getdata())
    changed = sum(1 for x, y in zip(pa, pb) if abs(x[0] - y[0]) + abs(x[1] - y[1]) + abs(x[2] - y[2]) > 30)
    return changed / max(1, len(pa))


def inside(args):
    display = ":251"
    out_dir = Path(args.output_dir)
    marker = out_dir / ".zen-glance-interaction-output"
    if out_dir.exists():
        if not marker.exists():
            raise SystemExit(f"refusing to replace non-harness output directory: {out_dir}")
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True)
    marker.write_text("created by scripts/test-glance-interaction.py\n")
    base = Path(tempfile.mkdtemp(prefix="zen-glance-interaction-"))
    xvfb = None
    server = None
    proc = None
    checks = []

    def check(name, passed, detail):
        checks.append({"name": name, "passed": bool(passed), "detail": detail})
        return passed

    try:
        run(["ip", "link", "set", "lo", "up"])
        xvfb = subprocess.Popen(
            ["Xvfb", display, "-screen", "0", "1600x1000x24"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(0.5)
        env = os.environ.copy()
        env["DISPLAY"] = display
        server = subprocess.Popen(
            ["python3", "-m", "http.server", "8123", "--bind", "127.0.0.1", "-d", str(FIXTURES)],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(0.5)
        profile = base / "profile"
        env["ZEN_BROWSER_PROFILE_ROOT"] = str(profile)
        proc = subprocess.Popen(
            [str(CANDIDATE), HOST_URL],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        wid = window_for_pid(proc.pid, display)
        if not wid:
            print(json.dumps({"passed": False, "error": "no candidate window"}))
            return 1
        time.sleep(4.0)
        xdo(["windowsize", wid, str(WIDTH), str(HEIGHT)], display)
        xdo(["windowmove", wid, "0", "0"], display)
        time.sleep(2.0)

        host_shot = out_dir / "01-host.png"
        capture_window(wid, display, host_shot)

        # Shift+click the centered host link to open the Glance overlay.
        xdo(["mousemove", str(WIDTH // 2), str(HEIGHT // 2)], display)
        xdo(["keydown", "shift"], display)
        time.sleep(0.2)
        xdo(["click", "1"], display)
        xdo(["keyup", "shift"], display)
        time.sleep(3.0)
        glance_shot = out_dir / "02-glance-open.png"
        capture_window(wid, display, glance_shot)
        open_diff = diff_fraction(host_shot, glance_shot, (0, 0, WIDTH, HEIGHT))
        check("glance opens on shift+click", open_diff > 0.02, {"diff_fraction": round(open_diff, 4)})

        input_box = (
            int(CONTENT_X + 20) + 4,
            int(CONTENT_Y + 100) + 4,
            int(CONTENT_X + 220) - 4,
            int(CONTENT_Y + 134) - 4,
        )
        before_type = region_stats(glance_shot, input_box)

        # Click the fixed input inside the Glance preview and type into it.
        xdo(["mousemove", str(int(CONTENT_X + 120)), str(int(CONTENT_Y + 117))], display)
        xdo(["click", "1"], display)
        time.sleep(0.8)
        xdo(["type", "--delay", "90", "zen"], display)
        time.sleep(1.2)
        typed_shot = out_dir / "03-glance-typed.png"
        capture_window(wid, display, typed_shot)
        after_type = region_stats(typed_shot, input_box)
        check(
            "keyboard typing reaches glance input",
            after_type["dark_pixels"] > before_type["dark_pixels"] + 15,
            {"before": before_type, "after": after_type},
        )

        # Wheel scroll inside the preview moves the striped page content.
        scroll_region = (int(CONTENT_X + 300), int(CONTENT_Y + 220), int(CONTENT_X + 700), int(CONTENT_Y + 520))
        xdo(["mousemove", str(int(CONTENT_X + 480)), str(int(CONTENT_Y + 330))], display)
        for _ in range(6):
            xdo(["click", "5"], display)
            time.sleep(0.15)
        time.sleep(1.2)
        scrolled_shot = out_dir / "04-glance-scrolled.png"
        capture_window(wid, display, scrolled_shot)
        scroll_diff = diff_fraction(typed_shot, scrolled_shot, scroll_region)
        check("wheel scroll moves glance content", scroll_diff > 0.02, {"diff_fraction": round(scroll_diff, 4)})

        # Click the fixed navigation link: the preview navigates to second.html.
        content_region = (int(CONTENT_X + 20), int(CONTENT_Y + 160), int(CONTENT_X + 620), int(CONTENT_Y + 560))
        before_nav = region_stats(scrolled_shot, content_region)
        xdo(["mousemove", str(int(CONTENT_X + 120)), str(int(CONTENT_Y + 50))], display)
        xdo(["click", "1"], display)
        time.sleep(3.0)
        nav_shot = out_dir / "05-glance-navigated.png"
        capture_window(wid, display, nav_shot)
        after_nav = region_stats(nav_shot, content_region)
        nav_diff = diff_fraction(scrolled_shot, nav_shot, content_region)
        green_before = before_nav["mean_rgb"][1] > before_nav["mean_rgb"][0]
        check(
            "link click navigates inside glance",
            nav_diff > 0.05 and green_before,
            {"diff_fraction": round(nav_diff, 4), "before": before_nav, "after": after_nav},
        )

        report = {
            "schema": 1,
            "passed": all(row["passed"] for row in checks),
            "method": "user+network namespace loopback only; exact release binary; xdotool X11 input; window captures",
            "window": [WIDTH, HEIGHT],
            "glance_content_origin": [CONTENT_X, CONTENT_Y],
            "checks": checks,
        }
        (out_dir / "glance-interaction-report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({"passed": report["passed"], "checks": len(checks), "output": str(out_dir)}))
        return 0 if report["passed"] else 1
    finally:
        if proc is not None:
            stop_process(proc)
        for extra in [server, xvfb]:
            if extra and extra.poll() is None:
                extra.terminate()
                try:
                    extra.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    extra.kill()
        shutil.rmtree(base, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--inside", action="store_true")
    parser.add_argument("--output-dir", default="target/glance-interaction")
    args = parser.parse_args()
    if args.inside:
        return inside(args)
    cmd = ["unshare", "-Urn", sys.executable, str(Path(__file__).resolve()), "--inside", "--output-dir", args.output_dir]
    return subprocess.call(cmd, cwd=ROOT)


if __name__ == "__main__":
    raise SystemExit(main())
