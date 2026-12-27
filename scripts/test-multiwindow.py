#!/usr/bin/env python3
"""Controlled same-profile multi-window persistence repro/validation."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import tempfile
import time

import psutil

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "fixtures"
PARENT_TIMEOUT = 12.0


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def run(cmd, env=None, check=True):
    result = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if check and result.returncode != 0:
        raise RuntimeError(f"{cmd}: {result.stderr or result.stdout}")
    return result


def xdotool(display, *args, check=True):
    return run(["xdotool", *args], env=dict(os.environ, DISPLAY=display), check=check)


def find_window(display, pid, timeout=15):
    deadline = time.monotonic() + timeout
    env = dict(os.environ, DISPLAY=display)
    while time.monotonic() < deadline:
        result = run(
            ["xdotool", "search", "--onlyvisible", "--name", "Zen Rust"],
            env=env,
            check=False,
        )
        for window in result.stdout.split():
            xprop = run(["xprop", "-id", window, "_NET_WM_PID"], env=env, check=False)
            if xprop.stdout.rsplit("=", 1)[-1].strip() == str(pid):
                return window
        time.sleep(0.2)
    raise TimeoutError(f"window for pid {pid} not found")


def activate(display, window):
    # Xvfb in this harness intentionally has no window manager. Raising is a
    # direct X11 operation; keyboard input below is sent explicitly to the target
    # window instead of relying on _NET_ACTIVE_WINDOW.
    xdotool(display, "windowraise", window, check=False)
    time.sleep(0.08)


def key(display, window, chord):
    activate(display, window)
    xdotool(display, "key", "--window", window, chord)
    time.sleep(0.15)


def type_text(display, window, text):
    activate(display, window)
    xdotool(display, "type", "--window", window, "--delay", "8", text)
    time.sleep(0.15)


def window_geometry(display, window):
    result = xdotool(display, "getwindowgeometry", "--shell", window)
    values = {}
    for line in result.stdout.splitlines():
        if "=" in line:
            name, value = line.split("=", 1)
            values[name] = int(value)
    return values


def click(display, window, rel_x, rel_y):
    geometry = window_geometry(display, window)
    x = geometry["X"] + rel_x
    y = geometry["Y"] + rel_y
    activate(display, window)
    xdotool(display, "mousemove", str(x), str(y))
    xdotool(display, "click", "1")
    time.sleep(0.25)


def capture(display, window, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    result = run(
        ["import", "-window", window, str(path)],
        env=dict(os.environ, DISPLAY=display),
        check=False,
    )
    return result.returncode == 0 and path.exists()


def wait_primary_owner(profile_root, pid, timeout=15):
    lock = profile_root / "default" / "owner-primary.lock"
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if int(lock.read_text().strip()) == pid:
                return True
        except (OSError, ValueError):
            pass
        time.sleep(0.1)
    raise TimeoutError(f"primary owner lock was not acquired by pid {pid}")


def launch(binary, display, profile_root, log_path, args=()):
    env = dict(
        os.environ,
        DISPLAY=display,
        ZEN_BROWSER_PROFILE_ROOT=str(profile_root),
        RUST_LOG="zen=info",
    )
    log = log_path.open("wb")
    process = subprocess.Popen(
        [str(binary), *args],
        env=env,
        stdout=log,
        stderr=subprocess.STDOUT,
    )
    return process, log


def stop_graceful(process, timeout=PARENT_TIMEOUT):
    if process.poll() is not None:
        return process.returncode
    try:
        os.kill(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        return process.poll()
    try:
        return process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=3)
        return None


def wait_content_processes(pid, minimum=1, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            count = len([
                child
                for child in psutil.Process(pid).children(recursive=True)
                if "--content-process" in child.cmdline()
            ])
            if count >= minimum:
                return count
        except psutil.Error:
            pass
        time.sleep(0.2)
    return 0


def read_json(path):
    if not path.exists():
        return None, "missing"
    try:
        return json.loads(path.read_text()), "ok"
    except Exception as error:
        return None, f"invalid: {error}"


def state_summary(state):
    if state is None:
        return {"tabs": [], "bookmarks": [], "history": [], "workspaces": [], "tab_ids": [], "duplicate_tab_ids": 0}
    tabs = [tab.get("url", "") for tab in state.get("tabs", [])]
    tab_ids = [tab.get("id", "") for tab in state.get("tabs", [])]
    return {
        "tabs": tabs,
        "bookmarks": [bookmark.get("url", "") for bookmark in state.get("bookmarks", [])],
        "history": [entry.get("url", "") for entry in state.get("history", [])],
        "workspaces": [workspace.get("name", "") for workspace in state.get("workspaces", [])],
        "tab_ids": tab_ids,
        "duplicate_tab_ids": len(tab_ids) - len(set(tab_ids)),
    }


def copy_seed_profile(seed_profile, target_profile):
    target_profile.mkdir(parents=True, exist_ok=True)
    target_default = target_profile / "default"
    target_default.mkdir(parents=True, exist_ok=True)
    shutil.copy2(seed_profile / "default" / "session.json", target_default / "session.json")


def interact_window(display, window, fixture_url, label):
    url = f"{fixture_url}?window={label}"
    key(display, window, "ctrl+l")
    type_text(display, window, url)
    key(display, window, "Return")
    time.sleep(1.0)
    key(display, window, "ctrl+d")
    # Physical mouse path: open the workspace dialog, click the name field,
    # type a distinct name, then click Create. Coordinates match the fixed dialog.
    click(display, window, 162, 777)
    click(display, window, 380, 310)
    type_text(display, window, f"Workspace-{label}")
    click(display, window, 524, 577)
    time.sleep(0.5)
    return url


def prepare_window(display, process, x, y):
    window = find_window(display, process.pid)
    xdotool(display, "windowmove", window, str(x), str(y), check=False)
    xdotool(display, "windowsize", window, "760", "800", check=False)
    time.sleep(0.3)
    return window


def seed_profile(binary, display, fixture_url, profile_root, output_dir):
    log_path = output_dir / "multiwindow-seed.log"
    process, log = launch(binary, display, profile_root, log_path, [f"{fixture_url}?seed=canonical"])
    try:
        window = find_window(display, process.pid)
        wait_content_processes(process.pid, 1)
        time.sleep(1.5)
        key(display, window, "ctrl+d")
        time.sleep(0.5)
    finally:
        rc = stop_graceful(process)
        log.close()
    session, status = read_json(profile_root / "default" / "session.json")
    return {
        "returncode": rc,
        "session_status": status,
        "seed_summary": state_summary(session),
        "seeded": bool(
            session
            and any("seed=canonical" in bookmark for bookmark in state_summary(session)["bookmarks"])
            and any("seed=canonical" in tab for tab in state_summary(session)["tabs"])
        ),
    }


def run_regular_pair(binary, display, fixture_url, seed_root, output_dir, name, close_order):
    profile_root = Path(tempfile.mkdtemp(prefix=f"zen-multi-{name}-"))
    copy_seed_profile(seed_root, profile_root)
    process_logs = []
    processes = {}
    windows = {}
    try:
        for label in ("a", "b"):
            log_path = output_dir / f"multiwindow-{name}-{label}.log"
            process, log = launch(binary, display, profile_root, log_path)
            process_logs.append(log)
            processes[label] = process
            if label == "a":
                wait_primary_owner(profile_root, process.pid)
            windows[label] = prepare_window(display, process, 0 if label == "a" else 800, 30)
            wait_content_processes(process.pid, 1)
        time.sleep(1.0)
        captures = {}
        for label in ("a", "b"):
            shot = output_dir / f"multiwindow-{name}-initial-{label}.png"
            captures[f"initial_{label}"] = capture(display, windows[label], shot)
        interacted = {}
        for label in ("a", "b"):
            interacted[label] = interact_window(display, windows[label], fixture_url, f"{name}-{label}")
            time.sleep(0.5)
        for label in ("a", "b"):
            shot = output_dir / f"multiwindow-{name}-after-interaction-{label}.png"
            captures[f"after_interaction_{label}"] = capture(display, windows[label], shot)
        time.sleep(6.0)

        order = ("a", "b") if close_order == "ab" else ("b", "a")
        returncodes = {}
        for label in order:
            returncodes[label] = stop_graceful(processes[label])
            time.sleep(0.3)

        canonical, canonical_status = read_json(profile_root / "default" / "session.json")
        instance, instance_status = read_json(profile_root / "default" / "instances" / "window-1" / "session.json")
        leftover_scratch_dirs = sorted(
            str(path.relative_to(profile_root))
            for path in (profile_root / "default" / "instances").glob("window-*/scratch-*")
            if path.exists()
        )
        canonical_summary = state_summary(canonical)
        instance_summary = state_summary(instance)
        a_url = interacted["a"]
        b_url = interacted["b"]
        result = {
            "case": name,
            "close_order": close_order,
            "profile_root": str(profile_root),
            "returncodes": returncodes,
            "captures": captures,
            "interacted": interacted,
            "canonical_status": canonical_status,
            "instance_status": instance_status,
            "canonical_summary": canonical_summary,
            "instance_summary": instance_summary,
            "canonical_contains_a_bookmark": a_url in canonical_summary["bookmarks"],
            "canonical_contains_b_bookmark": b_url in canonical_summary["bookmarks"],
            "canonical_contains_a_history": a_url in canonical_summary["history"],
            "canonical_contains_b_history": b_url in canonical_summary["history"],
            "canonical_contains_a_workspace": f"Workspace-{name}-a" in canonical_summary["workspaces"],
            "canonical_contains_b_workspace": f"Workspace-{name}-b" in canonical_summary["workspaces"],
            "instance_contains_b_bookmark": b_url in instance_summary["bookmarks"],
            "instance_contains_b_history": b_url in instance_summary["history"],
            "leftover_scratch_dirs": leftover_scratch_dirs,
            "duplicate_tab_ids": canonical_summary["duplicate_tab_ids"],
        }
        result["divergent_hidden_instance_state"] = bool(
            (result["instance_contains_b_bookmark"] or result["instance_contains_b_history"])
            and not result["canonical_contains_b_bookmark"]
            and not result["canonical_contains_b_history"]
        )
        return result
    finally:
        for process in processes.values():
            if process.poll() is None:
                process.kill()
        for log in process_logs:
            if not log.closed:
                log.close()
        shutil.rmtree(profile_root, ignore_errors=True)


def run_regular_private(binary, display, fixture_url, seed_root, output_dir):
    name = "regular-private"
    profile_root = Path(tempfile.mkdtemp(prefix="zen-multi-rp-"))
    copy_seed_profile(seed_root, profile_root)
    before_private_dirs = set(Path("/tmp").glob("zen-private-*"))
    logs = []
    try:
        regular_log = output_dir / "multiwindow-regular-private-regular.log"
        private_log = output_dir / "multiwindow-regular-private-private.log"
        regular, log = launch(binary, display, profile_root, regular_log)
        logs.append(log)
        private, private_log_file = launch(binary, display, profile_root, private_log, ["--private"])
        logs.append(private_log_file)
        regular_window = prepare_window(display, regular, 0, 30)
        private_window = prepare_window(display, private, 800, 30)
        wait_content_processes(regular.pid, 1)
        wait_content_processes(private.pid, 1)
        regular_url = interact_window(display, regular_window, fixture_url, "rp-regular")
        private_url = interact_window(display, private_window, fixture_url, "rp-private")
        captures = {
            "regular": capture(display, regular_window, output_dir / "multiwindow-regular-private-regular.png"),
            "private": capture(display, private_window, output_dir / "multiwindow-regular-private-private.png"),
        }
        time.sleep(6.0)
        returncodes = {
            "private": stop_graceful(private),
            "regular": stop_graceful(regular),
        }
        canonical, canonical_status = read_json(profile_root / "default" / "session.json")
        summary = state_summary(canonical)
        after_private_dirs = set(Path("/tmp").glob("zen-private-*"))
        leaked = private_url in summary["bookmarks"] or private_url in summary["history"] or private_url in summary["tabs"]
        return {
            "case": name,
            "returncodes": returncodes,
            "captures": captures,
            "regular_url": regular_url,
            "private_url": private_url,
            "canonical_status": canonical_status,
            "canonical_summary": summary,
            "private_url_leaked_to_regular_profile": leaked,
            "new_private_dirs_remaining": sorted(str(path) for path in after_private_dirs - before_private_dirs),
        }
    finally:
        for process in (locals().get("regular"), locals().get("private")):
            if process is not None and process.poll() is None:
                process.kill()
        for log in logs:
            if not log.closed:
                log.close()
        shutil.rmtree(profile_root, ignore_errors=True)


def run_crash_primary(binary, display, fixture_url, seed_root, output_dir):
    name = "crash-primary"
    profile_root = Path(tempfile.mkdtemp(prefix="zen-multi-crash-"))
    copy_seed_profile(seed_root, profile_root)
    logs = []
    try:
        primary_log = output_dir / "multiwindow-crash-primary-a.log"
        secondary_log = output_dir / "multiwindow-crash-primary-b.log"
        primary, log = launch(binary, display, profile_root, primary_log)
        logs.append(log)
        wait_primary_owner(profile_root, primary.pid)
        secondary, log = launch(binary, display, profile_root, secondary_log)
        logs.append(log)
        primary_window = prepare_window(display, primary, 0, 30)
        secondary_window = prepare_window(display, secondary, 800, 30)
        wait_content_processes(primary.pid, 1)
        wait_content_processes(secondary.pid, 1)
        primary_url = interact_window(display, primary_window, fixture_url, "crash-a")
        secondary_url = interact_window(display, secondary_window, fixture_url, "crash-b")
        time.sleep(6.0)
        os.kill(primary.pid, signal.SIGKILL)
        primary.wait(timeout=5)
        time.sleep(1.5)
        capture(display, secondary_window, output_dir / "multiwindow-crash-secondary-survives.png")

        # Restart while the read-only survivor is still active. The crashed
        # primary's stale lock is reclaimed by this third process, making it the
        # single writer; the survivor must neither become a writer nor clear the
        # crash marker merely because it is still open.
        restart_log = output_dir / "multiwindow-crash-restart.log"
        restart, log = launch(binary, display, profile_root, restart_log)
        logs.append(log)
        restart_window = prepare_window(display, restart, 0, 30)
        wait_content_processes(restart.pid, 1)
        try:
            restart_primary_owner = int((profile_root / "default" / "owner-primary.lock").read_text().strip()) == restart.pid
        except (OSError, ValueError):
            restart_primary_owner = False
        secondary_active_when_restart_started = secondary.poll() is None
        time.sleep(1.0)
        capture(display, restart_window, output_dir / "multiwindow-crash-restart.png")
        secondary_rc = stop_graceful(secondary)
        canonical_after_close, status_after_close = read_json(profile_root / "default" / "session.json")
        restart_rc = stop_graceful(restart)
        canonical_final, status_final = read_json(profile_root / "default" / "session.json")
        summary = state_summary(canonical_final)
        return {
            "case": name,
            "primary_url": primary_url,
            "secondary_url": secondary_url,
            "primary_killed": primary.returncode == -signal.SIGKILL,
            "restart_primary_owner": restart_primary_owner,
            "secondary_active_when_restart_started": secondary_active_when_restart_started,
            "secondary_returncode": secondary_rc,
            "restart_returncode": restart_rc,
            "status_after_close": status_after_close,
            "status_final": status_final,
            "after_close_summary": state_summary(canonical_after_close),
            "final_summary": summary,
            "final_contains_primary_bookmark": primary_url in summary["bookmarks"],
            "final_contains_secondary_bookmark": secondary_url in summary["bookmarks"],
            "final_contains_primary_history": primary_url in summary["history"],
            "final_contains_secondary_history": secondary_url in summary["history"],
            "duplicate_tab_ids": summary["duplicate_tab_ids"],
        }
    finally:
        for process in (locals().get("primary"), locals().get("secondary"), locals().get("restart")):
            if process is not None and process.poll() is None:
                process.kill()
        for log in logs:
            if not log.closed:
                log.close()
        shutil.rmtree(profile_root, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target" / "release" / "zen"))
    parser.add_argument("--output-dir", default=str(ROOT / "target" / "multiwindow-evidence"))
    parser.add_argument("--report-only", action="store_true")
    args = parser.parse_args()
    binary = Path(args.binary).resolve()
    output_dir = Path(args.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    if not binary.exists():
        raise SystemExit(f"missing binary: {binary}")

    display = f":{150 + os.getpid() % 25}"
    xvfb_log = (output_dir / "multiwindow-xvfb.log").open("wb")
    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1600x900x24"],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    fixture_port = free_port()
    fixture_log = (output_dir / "multiwindow-fixture.log").open("wb")
    fixture = subprocess.Popen(
        ["python3", "-u", "-m", "http.server", str(fixture_port), "--bind", "127.0.0.1", "-d", str(FIXTURES)],
        stdout=fixture_log,
        stderr=subprocess.STDOUT,
    )
    fixture_url = f"http://127.0.0.1:{fixture_port}/visual-dashboard.html"
    seed_root = Path(tempfile.mkdtemp(prefix="zen-multi-seed-"))
    report = {
        "binary": str(binary),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "display": display,
        "fixture_url": fixture_url,
    }
    try:
        time.sleep(0.6)
        report["seed"] = seed_profile(binary, display, fixture_url, seed_root, output_dir)
        report["cases"] = [
            run_regular_pair(binary, display, fixture_url, seed_root, output_dir, "rr-ab", "ab"),
            run_regular_pair(binary, display, fixture_url, seed_root, output_dir, "rr-ba", "ba"),
            run_regular_private(binary, display, fixture_url, seed_root, output_dir),
            run_crash_primary(binary, display, fixture_url, seed_root, output_dir),
        ]
        seed_summary = report["seed"]["seed_summary"]
        report["seed_visible_in_canonical"] = any("seed=canonical" in url for url in seed_summary["tabs"])
        report["json_valid"] = all(
            case.get("canonical_status") in {"ok", "missing", None} or case.get("status_final") == "ok"
            for case in report["cases"]
        )
        report["duplicate_ids"] = sum(case.get("duplicate_tab_ids", 0) for case in report["cases"])
        report["private_leaks"] = any(case.get("private_url_leaked_to_regular_profile") for case in report["cases"])
        try:
            fixture_hits = (output_dir / "multiwindow-fixture.log").read_text()
        except OSError:
            fixture_hits = ""
        expected_queries = [
            "seed=canonical",
            "window=rr-ab-a",
            "window=rr-ab-b",
            "window=rr-ba-a",
            "window=rr-ba-b",
            "window=rp-regular",
            "window=rp-private",
            "window=crash-a",
            "window=crash-b",
        ]
        report["missing_fixture_hits"] = [
            query for query in expected_queries if query not in fixture_hits
        ]
        report["hidden_divergent_instances"] = [
            case["case"] for case in report["cases"] if case.get("divergent_hidden_instance_state")
        ]
        # Protected read-only fallback criteria: valid canonical JSON, no duplicate IDs,
        # no private leakage, no hidden writable instance session divergence, and primary
        # crash data surviving restart where it had reached disk.
        pair_ok = all(
            case["canonical_status"] == "ok"
            and case["canonical_contains_a_bookmark"]
            and case["canonical_contains_a_history"]
            and case["canonical_contains_a_workspace"]
            and not case["canonical_contains_b_bookmark"]
            and not case["canonical_contains_b_history"]
            and not case["canonical_contains_b_workspace"]
            and not case["divergent_hidden_instance_state"]
            and not case["leftover_scratch_dirs"]
            and case["duplicate_tab_ids"] == 0
            for case in report["cases"] if case["case"].startswith("rr-")
        )
        crash = next(case for case in report["cases"] if case["case"] == "crash-primary")
        crash_ok = (
            crash["status_final"] == "ok"
            and crash["restart_primary_owner"]
            and crash["secondary_active_when_restart_started"]
            and crash["final_contains_primary_bookmark"]
            and crash["final_contains_primary_history"]
            and not crash["final_contains_secondary_bookmark"]
            and not crash["final_contains_secondary_history"]
            and crash["duplicate_tab_ids"] == 0
        )
        private = next(case for case in report["cases"] if case["case"] == "regular-private")
        protected = bool(
            report["seed"]["seeded"]
            and not report["missing_fixture_hits"]
            and pair_ok
            and crash_ok
            and not private["private_url_leaked_to_regular_profile"]
            and not private["new_private_dirs_remaining"]
        )
        report["protected_read_only_fallback_passed"] = protected
        report["passed"] = protected
        (output_dir / "multiwindow-report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({
            "seeded": report["seed"]["seeded"],
            "hidden_divergent_instances": report["hidden_divergent_instances"],
            "private_leaks": report["private_leaks"],
            "protected_read_only_fallback_passed": protected,
        }, indent=2))
        if not args.report_only and not protected:
            raise SystemExit(1)
    finally:
        fixture.terminate()
        xvfb.terminate()
        for process in (fixture, xvfb):
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
        fixture_log.close()
        xvfb_log.close()
        shutil.rmtree(seed_root, ignore_errors=True)


if __name__ == "__main__":
    main()
