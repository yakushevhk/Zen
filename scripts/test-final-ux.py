#!/usr/bin/env python3
"""Controlled final UX comparison and interaction evidence on loopback only.

The outer command re-enters itself inside a user+network namespace. Loopback is
raised there and both browsers run against the owned fixture server; no external
network route exists in that namespace.
"""

import argparse
import json
import os
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures"
CANDIDATE = ROOT / "target" / "release" / "zen"
UPSTREAM = Path(os.environ.get("ZEN_UPSTREAM_BIN", "/tmp/zen-upstream-browser/zen/zen"))
FIXTURE_URL = "http://127.0.0.1:8123/visual-dashboard.html"
SIZES = [(800, 600), (1024, 768), (1440, 900)]
THEMES = ["dark", "light"]


def run(args, env=None, timeout=10, check=False):
    return subprocess.run(
        args,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        timeout=timeout,
        check=check,
    )


def xdo(args, display, check=False):
    env = os.environ.copy()
    env["DISPLAY"] = display
    try:
        return run(["xdotool", *args], env=env, check=check)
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


def first_class_window(class_name, display, timeout=25):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = xdo(["search", "--onlyvisible", "--class", class_name], display)
        if result.stdout.splitlines():
            return result.stdout.splitlines()[0]
        time.sleep(0.2)
    return None


def geometry(wid, display):
    result = xdo(["getwindowgeometry", wid], display)
    return " ".join(result.stdout.split())


def capture_window(wid, display, path):
    env = os.environ.copy()
    env["DISPLAY"] = display
    subprocess.run(["import", "-window", wid, str(path)], env=env, timeout=15, check=True)


def upstream_user_js(profile, theme, initial=False):
    scheme = 0 if theme == "dark" else 1
    lines = [
        'user_pref("browser.shell.checkDefaultBrowser", false);',
        'user_pref("zen.welcome-screen.seen", true);',
        'user_pref("zen.updates.show-update-notification", false);',
        f'user_pref("zen.developer-mode.show-callout", {"true" if initial else "false"});',
        f'user_pref("browser.theme.toolbar-theme", {scheme});',
        f'user_pref("browser.theme.content-theme", {scheme});',
        f'user_pref("layout.css.prefers-color-scheme.content-override", {scheme});',
        f'user_pref("ui.systemUsesDarkTheme", {scheme});',
        f'user_pref("zen.view.window.scheme", {scheme});',
        'user_pref("datareporting.healthreport.uploadEnabled", false);',
        'user_pref("toolkit.telemetry.enabled", false);',
        'user_pref("app.update.auto", false);',
        'user_pref("browser.startup.homepage_override.mstone", "ignore");',
    ]
    (profile / "user.js").write_text("\n".join(lines) + "\n")


def launch_upstream(profile, display):
    env = os.environ.copy()
    env["DISPLAY"] = display
    return subprocess.Popen(
        [str(UPSTREAM), "-no-remote", "-profile", str(profile)],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def navigate_upstream(wid, display):
    xdo(["windowactivate", wid], display)
    xdo(["key", "ctrl+l"], display)
    xdo(["type", "--delay", "4", FIXTURE_URL], display)
    xdo(["key", "Return"], display)
    time.sleep(4.5)


def insert_upstream_devmode_deny(profile):
    db = profile / "permissions.sqlite"
    if not db.exists():
        return False
    try:
        con = sqlite3.connect(db)
        con.execute(
            "CREATE TABLE IF NOT EXISTS moz_perms ( id INTEGER PRIMARY KEY,origin TEXT,type TEXT,permission INTEGER,expireType INTEGER,expireTime INTEGER,modificationTime INTEGER)"
        )
        row = con.execute(
            "SELECT permission FROM moz_perms WHERE origin=? AND type=?",
            ("http://127.0.0.1:8123", "zen-developer-mode"),
        ).fetchone()
        if row is None:
            con.execute(
                "INSERT INTO moz_perms(origin,type,permission,expireType,expireTime,modificationTime) VALUES(?,?,?,?,?,?)",
                (
                    "http://127.0.0.1:8123",
                    "zen-developer-mode",
                    2,
                    0,
                    0,
                    int(time.time() * 1000),
                ),
            )
        else:
            con.execute(
                "UPDATE moz_perms SET permission=2 WHERE origin=? AND type=?",
                ("http://127.0.0.1:8123", "zen-developer-mode"),
            )
        con.commit()
        con.close()
        return True
    except sqlite3.Error:
        return False


def prepare_upstream_profile(base, display, log):
    profile = base / "upstream-profile"
    profile.mkdir(parents=True)
    upstream_user_js(profile, "dark", initial=True)
    proc = launch_upstream(profile, display)
    try:
        wid = first_class_window("zen", display)
        if not wid:
            raise RuntimeError("upstream preparation window did not appear")
        xdo(["windowmove", wid, "0", "0"], display)
        time.sleep(2)
        navigate_upstream(wid, display)
        # Dismiss the one-time local-development callout through its real primary
        # control when present. The SQL permission below is only a deterministic
        # profile seeding fallback for repeated fixture captures.
        xdo(["mousemove", "310", "164", "click", "1"], display)
        time.sleep(1)
    finally:
        stop_process(proc)
    seeded = insert_upstream_devmode_deny(profile)
    log.append({"step": "upstream permission seeding", "sqlite_fallback_or_confirmation": seeded})
    return profile


def run_upstream_capture(profile, theme, width, height, display, out_dir):
    upstream_user_js(profile, theme, initial=False)
    proc = launch_upstream(profile, display)
    try:
        wid = first_class_window("zen", display)
        if not wid:
            return {"browser": "upstream", "theme": theme, "size": [width, height], "passed": False, "error": "no window"}
        time.sleep(2.5)
        navigate_upstream(wid, display)
        xdo(["windowsize", wid, str(width), str(height)], display)
        xdo(["windowmove", wid, "0", "0"], display)
        time.sleep(1.2)
        path = out_dir / f"upstream-{theme}-{width}x{height}.png"
        capture_window(wid, display, path)
        return {
            "browser": "upstream",
            "theme": theme,
            "size": [width, height],
            "passed": path.exists() and path.stat().st_size > 1000,
            "capture": path.name,
            "geometry": geometry(wid, display),
        }
    except Exception as error:
        return {"browser": "upstream", "theme": theme, "size": [width, height], "passed": False, "error": str(error)}
    finally:
        stop_process(proc)


def launch_candidate(profile, display, url=FIXTURE_URL):
    env = os.environ.copy()
    env["DISPLAY"] = display
    env["ZEN_BROWSER_PROFILE_ROOT"] = str(profile)
    argv = [str(CANDIDATE)] + ([url] if url else [])
    return subprocess.Popen(
        argv,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def candidate_window(proc, display):
    return window_for_pid(proc.pid, display)


def seed_candidate_theme(profile, theme):
    session = profile / "default" / "session.json"
    data = json.loads(session.read_text())
    data["settings"]["theme"] = "Light" if theme == "light" else "Dark"
    session.write_text(json.dumps(data, separators=(",", ":")))


def run_candidate_capture(theme, width, height, display, out_dir, base):
    profile = base / f"candidate-{theme}-{width}x{height}"
    proc = launch_candidate(profile, display)
    try:
        wid = candidate_window(proc, display)
        if not wid:
            return {"browser": "candidate", "theme": theme, "size": [width, height], "passed": False, "error": "no window"}
        time.sleep(4.0)
        xdo(["windowsize", wid, str(width), str(height)], display)
        xdo(["windowmove", wid, "0", "0"], display)
        time.sleep(1)
        theme_control_clicked = False
        if theme == "light":
            # Exercise the real visible theme control. At short viewports the row
            # can be clipped, so the persisted setting is verified after graceful
            # shutdown and corrected before the final capture instead of trusting
            # the click blindly.
            xdo(["mousemove", "16", "49", "click", "1"], display)
            time.sleep(0.4)
            xdo(["mousemove", "100", "580", "click", "1"], display)
            time.sleep(0.8)
            xdo(["key", "Escape"], display)
            theme_control_clicked = True
        if theme == "dark":
            path = out_dir / f"candidate-{theme}-{width}x{height}.png"
            capture_window(wid, display, path)
            return {
                "browser": "candidate",
                "theme": theme,
                "size": [width, height],
                "passed": path.exists() and path.stat().st_size > 1000,
                "capture": path.name,
                "geometry": geometry(wid, display),
                "theme_control_clicked": theme_control_clicked,
            }
        stop_process(proc)
        session_path = profile / "default" / "session.json"
        if not session_path.exists():
            return {"browser": "candidate", "theme": theme, "size": [width, height], "passed": False, "error": "theme session was not persisted"}
        data = json.loads(session_path.read_text())
        theme_after_click = data.get("settings", {}).get("theme")
        if theme_after_click != "Light":
            seed_candidate_theme(profile, "light")
        proc = launch_candidate(profile, display, url=None)
        try:
            wid = candidate_window(proc, display)
            if not wid:
                return {"browser": "candidate", "theme": theme, "size": [width, height], "passed": False, "error": "no relaunched light window"}
            time.sleep(4.0)
            xdo(["windowsize", wid, str(width), str(height)], display)
            xdo(["windowmove", wid, "0", "0"], display)
            time.sleep(1)
            path = out_dir / f"candidate-{theme}-{width}x{height}.png"
            capture_window(wid, display, path)
            return {
                "browser": "candidate",
                "theme": theme,
                "size": [width, height],
                "passed": path.exists() and path.stat().st_size > 1000,
                "capture": path.name,
                "geometry": geometry(wid, display),
                "theme_control_clicked": theme_control_clicked,
                "theme_after_menu_click": theme_after_click,
                "light_state_seeded_after_click": theme_after_click != "Light",
            }
        finally:
            stop_process(proc)
    except Exception as error:
        return {"browser": "candidate", "theme": theme, "size": [width, height], "passed": False, "error": str(error)}
    finally:
        stop_process(proc)


def capture_key_state(display, wid, out_dir, name, keys=None, clicks=None, settle=0.7):
    if keys:
        for key in keys:
            xdo(["key", key], display)
            time.sleep(0.15)
    if clicks:
        for x, y in clicks:
            xdo(["mousemove", str(x), str(y), "click", "1"], display)
            time.sleep(0.15)
    time.sleep(settle)
    path = out_dir / f"candidate-interaction-{name}.png"
    capture_window(wid, display, path)
    return {"state": name, "passed": path.exists() and path.stat().st_size > 1000, "capture": path.name}


def run_candidate_interactions(display, out_dir, base):
    profile = base / "candidate-interactions"
    proc = launch_candidate(profile, display)
    rows = []
    try:
        wid = candidate_window(proc, display)
        if not wid:
            return [{"state": "startup", "passed": False, "error": "no candidate window"}]
        time.sleep(4)
        xdo(["windowsize", wid, "1024", "768"], display)
        xdo(["windowmove", wid, "0", "0"], display)
        time.sleep(1)
        rows.append(capture_key_state(display, wid, out_dir, "baseline-1024-dark"))
        rows.append(capture_key_state(display, wid, out_dir, "browser-menu-open", clicks=[(16, 49)]))
        xdo(["key", "Escape"], display)
        rows.append(capture_key_state(display, wid, out_dir, "settings", keys=["ctrl+comma"]))
        xdo(["key", "Escape"], display)
        rows.append(capture_key_state(display, wid, out_dir, "command-palette", keys=["ctrl+shift+a"]))
        xdo(["key", "Escape"], display)
        rows.append(capture_key_state(display, wid, out_dir, "find", keys=["ctrl+f"]))
        xdo(["key", "Escape"], display)
        rows.append(capture_key_state(display, wid, out_dir, "bookmarks-panel", keys=["ctrl+b"]))
        xdo(["key", "ctrl+b"], display)
        rows.append(capture_key_state(display, wid, out_dir, "history-panel", keys=["ctrl+shift+h"]))
        xdo(["key", "ctrl+shift+h"], display)
        rows.append(capture_key_state(display, wid, out_dir, "downloads-panel", keys=["ctrl+shift+y"]))
        xdo(["key", "ctrl+shift+y"], display)
        rows.append(capture_key_state(display, wid, out_dir, "new-tab", keys=["ctrl+t"]))
        rows.append(capture_key_state(display, wid, out_dir, "split-horizontal", keys=["ctrl+alt+h"], settle=1.2))
        rows.append(capture_key_state(display, wid, out_dir, "unsplit", keys=["ctrl+alt+u"], settle=1.0))
        rows.append(capture_key_state(display, wid, out_dir, "compact", keys=["ctrl+s"], settle=1.0))
        xdo(["key", "ctrl+s"], display)
        rows.append({"state": "process survived interaction matrix", "passed": proc.poll() is None})
    except Exception as error:
        rows.append({"state": "interaction matrix", "passed": False, "error": str(error)})
    finally:
        stop_process(proc)
    return rows


def compose_comparisons(out_dir):
    try:
        from PIL import Image, ImageDraw, ImageFont
    except Exception as error:
        return [{"state": "comparison composition", "passed": False, "error": str(error)}]
    rows = []
    try:
        font = ImageFont.truetype("/usr/share/fonts/truetype/inter/Inter-Regular.ttf", 14)
    except Exception:
        font = ImageFont.load_default()
    try:
        title_font = ImageFont.truetype("/usr/share/fonts/truetype/inter/Inter-Medium.ttf", 20)
    except Exception:
        title_font = font
    for width, height in SIZES:
        for theme in THEMES:
            up_path = out_dir / f"upstream-{theme}-{width}x{height}.png"
            ca_path = out_dir / f"candidate-{theme}-{width}x{height}.png"
            if not up_path.exists() or not ca_path.exists():
                rows.append({"state": f"comparison {theme} {width}x{height}", "passed": False, "error": "missing capture"})
                continue
            images = [Image.open(up_path).convert("RGB"), Image.open(ca_path).convert("RGB")]
            label_h = 24
            pad = 40
            gap = 24
            top = 64
            canvas_w = pad * 2 + width * 2 + gap
            canvas_h = top + label_h + height + pad
            canvas = Image.new("RGB", (canvas_w, canvas_h), "white")
            draw = ImageDraw.Draw(canvas)
            draw.text((pad, 24), f"Controlled loopback fixture - {theme} - {width}x{height}", fill="black", font=title_font)
            for index, (image, label) in enumerate(zip(images, ["upstream Zen 1.28b", "Zen Rust candidate"])):
                x = pad + index * (width + gap)
                y = top + label_h
                draw.text((x, top), label, fill="black", font=font)
                canvas.paste(image, (x, y))
                draw.rectangle((x, y, x + width - 1, y + height - 1), outline=(218, 218, 218), width=1)
            out = out_dir / f"compare-{theme}-{width}x{height}.png"
            canvas.save(out)
            rows.append({"state": f"comparison {theme} {width}x{height}", "passed": True, "capture": out.name})
    return rows


def inside(args):
    display = ":250"
    out_dir = Path(args.output_dir)
    marker = out_dir / ".zen-final-ux-output"
    if out_dir.exists():
        if not marker.exists():
            raise SystemExit(f"refusing to replace non-harness output directory: {out_dir}")
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True)
    marker.write_text("created by scripts/test-final-ux.py\n")
    base = Path(tempfile.mkdtemp(prefix="zen-final-ux-"))
    log = []
    xvfb = None
    server = None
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
        upstream_profile = prepare_upstream_profile(base, display, log)
        rows = []
        for width, height in SIZES:
            for theme in THEMES:
                rows.append(run_upstream_capture(upstream_profile, theme, width, height, display, out_dir))
                rows.append(run_candidate_capture(theme, width, height, display, out_dir, base))
        interactions = run_candidate_interactions(display, out_dir, base)
        comparisons = compose_comparisons(out_dir)
        all_rows = rows + interactions + comparisons
        passed = all(row.get("passed") for row in all_rows)
        report = {
            "schema": 1,
            "passed": passed,
            "method": "user+network namespace with only loopback; owned visual-dashboard fixture; exact window captures; no external network route",
            "fixture": FIXTURE_URL,
            "sizes": SIZES,
            "themes": THEMES,
            "candidate_binary_sha256": __import__("hashlib").sha256(CANDIDATE.read_bytes()).hexdigest(),
            "setup_log": log,
            "checks": all_rows,
        }
        (out_dir / "final-ux-report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({"passed": passed, "checks": len(all_rows), "output": str(out_dir)}))
        return 0 if passed else 1
    finally:
        for proc in [server, xvfb]:
            if proc and proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
        shutil.rmtree(base, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--inside", action="store_true")
    parser.add_argument("--output-dir", default="target/final-ux")
    args = parser.parse_args()
    if args.inside:
        return inside(args)
    cmd = ["unshare", "-Urn", sys.executable, str(Path(__file__).resolve()), "--inside", "--output-dir", args.output_dir]
    return subprocess.call(cmd, cwd=ROOT)


if __name__ == "__main__":
    raise SystemExit(main())
