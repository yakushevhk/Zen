#!/usr/bin/env python3
"""Controlled process-lifecycle matrix for the Linux/X11 preview."""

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
GRACEFUL = {signal.SIGTERM: "SIGTERM", signal.SIGINT: "SIGINT", signal.SIGHUP: "SIGHUP"}
ABRUPT = {signal.SIGKILL: "SIGKILL"}
PARENT_TIMEOUT = 12.0
CHILD_TIMEOUT = 4.0


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def new_process_group():
    os.setpgid(0, 0)


def wait_content_children(pid, expected, timeout=45.0):
    deadline = time.monotonic() + timeout
    last = []
    stable = 0
    while time.monotonic() < deadline:
        try:
            children = [
                child
                for child in psutil.Process(pid).children(recursive=True)
                if "--content-process" in child.cmdline()
            ]
        except (psutil.Error, FileNotFoundError):
            children = []
        if len(children) == expected and [child.pid for child in children] == last:
            stable += 1
            if stable >= 2:
                return children
        else:
            stable = 0
        last = [child.pid for child in children]
        time.sleep(0.15)
    raise TimeoutError(f"expected {expected} content processes, saw {len(last)}")


def process_group(pid):
    try:
        return os.getpgid(pid)
    except (ProcessLookupError, PermissionError):
        return None


def process_alive(pid):
    if pid is None:
        return False
    try:
        process = psutil.Process(pid)
        return process.status() != psutil.STATUS_ZOMBIE
    except psutil.Error:
        return False


def wait_owned_exit(pids, timeout):
    deadline = time.monotonic() + timeout
    remaining = list(pids)
    while time.monotonic() < deadline:
        remaining = [pid for pid in remaining if process_alive(pid)]
        if not remaining:
            return []
        time.sleep(0.05)
    return remaining


def read_session(profile_root):
    path = profile_root / "default" / "session.json"
    if not path.exists():
        return None, "missing"
    try:
        return json.loads(path.read_text()), "ok"
    except Exception as error:
        return None, f"invalid: {error}"


def find_window_for_pid(display, pid):
    env = dict(os.environ, DISPLAY=display)
    result = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--name", "Zen Rust"],
        env=env,
        capture_output=True,
        text=True,
    )
    for window in result.stdout.split():
        xprop = subprocess.run(
            ["xprop", "-id", window, "_NET_WM_PID"],
            env=env,
            capture_output=True,
            text=True,
        )
        if str(pid) in xprop.stdout:
            return window
    return None


def capture_window(display, pid, destination):
    if not shutil.which("import"):
        return False, "import unavailable"
    window = find_window_for_pid(display, pid)
    if not window:
        return False, "window not found"
    result = subprocess.run(
        ["import", "-window", window, str(destination)],
        env=dict(os.environ, DISPLAY=display),
        capture_output=True,
        text=True,
    )
    return result.returncode == 0 and destination.exists(), result.stderr.strip()


def launch_browser(binary, display, fixture_url, profile_root, tabs, log_path):
    env = dict(
        os.environ,
        DISPLAY=display,
        ZEN_BROWSER_PROFILE_ROOT=str(profile_root),
        RUST_LOG="zen=info",
    )
    log = log_path.open("wb")
    process = subprocess.Popen(
        [str(binary), "--benchmark-tabs", str(tabs), fixture_url],
        env=env,
        stdout=log,
        stderr=subprocess.STDOUT,
        preexec_fn=new_process_group,
    )
    return process, log


def terminate_exact(process):
    if process.poll() is None:
        try:
            process.kill()
        except ProcessLookupError:
            pass


def run_case(binary, display, fixture_url, output_dir, work, tabs, sig, seed_session, capture):
    name = f"{GRACEFUL.get(sig, ABRUPT.get(sig)).lower()}-{tabs}"
    profile_root = work / f"profile-{name}"
    default_profile = profile_root / "default"
    default_profile.mkdir(parents=True)
    seed_marker_url = "http://127.0.0.1/lifecycle-seed-bookmark"
    if sig == signal.SIGKILL and seed_session:
        seed_state = json.loads(seed_session)
        seed_state.setdefault("bookmarks", []).append(
            {
                "id": "lifecycle-seed-bookmark",
                "url": seed_marker_url,
                "title": "Lifecycle seed bookmark",
                "folder": "lifecycle",
                "created_unix": 1,
                "updated_unix": 1,
            }
        )
        seed_session = json.dumps(seed_state).encode()
        (default_profile / "session.json").write_bytes(seed_session)

    log_path = output_dir / f"lifecycle-2220-{name}.log"
    process, log = launch_browser(binary, display, fixture_url, profile_root, tabs, log_path)
    group_sentinel = subprocess.Popen(
        ["python3", "-c", "import time; time.sleep(120)"],
        preexec_fn=lambda: os.setpgid(0, process.pid),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    started = time.monotonic()
    result = {
        "case": name,
        "tabs": tabs,
        "signal": GRACEFUL.get(sig, ABRUPT.get(sig)),
        "parent_pid": process.pid,
        "process_group": os.getpgid(process.pid),
        "group_sentinel_pid": group_sentinel.pid,
    }
    content_pids = []
    try:
        children = wait_content_children(process.pid, tabs)
        content_pids = [child.pid for child in children]
        result["content_pid_count_before"] = len(content_pids)
        result["content_pids_before"] = content_pids
        result["content_process_groups"] = sorted(
            {process_group(pid) for pid in content_pids if process_group(pid) is not None}
        )
        result["group_sentinel_process_group"] = process_group(group_sentinel.pid)
        result["same_process_group_proven"] = (
            result["group_sentinel_process_group"] == result["process_group"]
            and result["content_process_groups"] == [result["process_group"]]
        )
        time.sleep(1.0)
        if capture:
            shot = output_dir / "lifecycle-2220-term-10-before.png"
            ok, detail = capture_window(display, process.pid, shot)
            result["screenshot"] = str(shot) if ok else None
            result["screenshot_detail"] = detail

        sent_at = time.monotonic()
        os.kill(process.pid, sig)
        try:
            returncode = process.wait(timeout=PARENT_TIMEOUT)
            parent_exit_seconds = time.monotonic() - sent_at
            result["parent_returncode"] = returncode
            result["parent_exit_seconds"] = round(parent_exit_seconds, 3)
            result["parent_bounded"] = parent_exit_seconds <= 8.5
        except subprocess.TimeoutExpired:
            result["parent_returncode"] = None
            result["parent_bounded"] = False
            terminate_exact(process)
        result["owned_content_alive_at_parent_exit"] = [
            pid for pid in content_pids if process_alive(pid)
        ]
        remaining = wait_owned_exit(content_pids, CHILD_TIMEOUT)
        result["owned_content_remaining_after_timeout"] = remaining
        result["owned_content_cleanup_bounded"] = not remaining
        result["group_sentinel_alive"] = process_alive(group_sentinel.pid)
    finally:
        terminate_exact(group_sentinel)
        try:
            group_sentinel.wait(timeout=2)
        except subprocess.TimeoutExpired:
            pass
        for pid in content_pids:
            if process_alive(pid):
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
        terminate_exact(process)
        log.close()

    result["elapsed_seconds"] = round(time.monotonic() - started, 3)
    session, session_status = read_session(profile_root)
    result["session_status"] = session_status
    result["preexisting_session_preserved"] = None
    if sig == signal.SIGKILL and session is not None:
        result["preexisting_session_preserved"] = any(
            bookmark.get("url") == seed_marker_url
            for bookmark in session.get("bookmarks", [])
        )
    if session is not None:
        result["session_tab_count"] = len(session.get("tabs", []))
        result["session_urls"] = sorted({tab.get("url", "") for tab in session.get("tabs", [])})
    result["clean_shutdown_marker_removed"] = not (
        default_profile / "clean-shutdown"
    ).exists()
    log_text = log_path.read_text(errors="replace") if log_path.exists() else ""
    result["graceful_signal_logged"] = "starting graceful browser shutdown" in log_text
    result["forced_timeout_logged"] = "forcing process exit" in log_text

    if sig in GRACEFUL:
        result["passed"] = all(
            [
                result.get("parent_returncode") == 0,
                result.get("parent_bounded") is True,
                result.get("owned_content_cleanup_bounded") is True,
                result.get("group_sentinel_alive") is True,
                result.get("same_process_group_proven") is True,
                result.get("session_tab_count") == tabs,
                result.get("clean_shutdown_marker_removed") is True,
                result.get("graceful_signal_logged") is True,
                result.get("forced_timeout_logged") is False,
            ]
        )
    else:
        result["passed"] = all(
            [
                result.get("parent_returncode") == -signal.SIGKILL,
                result.get("owned_content_cleanup_bounded") is True,
                result.get("group_sentinel_alive") is True,
                result.get("same_process_group_proven") is True,
                session_status in {"ok", "missing"},
                result.get("preexisting_session_preserved") is True,
                result.get("clean_shutdown_marker_removed") is False,
            ]
        )
    return result, (default_profile / "session.json").read_bytes() if (default_profile / "session.json").exists() else None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target" / "release" / "zen"))
    parser.add_argument("--output-dir", default=str(ROOT / "target" / "lifecycle-evidence"))
    args = parser.parse_args()
    binary = Path(args.binary).resolve()
    output_dir = Path(args.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    if not binary.exists():
        raise SystemExit(f"missing binary: {binary}")

    work = Path(tempfile.mkdtemp(prefix="zen-lifecycle-2220-"))
    display = f":{110 + os.getpid() % 40}"
    xvfb_log = (output_dir / "lifecycle-2220-xvfb.log").open("wb")
    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1280x900x24"],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    fixture_port = free_port()
    fixture_log = (output_dir / "lifecycle-2220-fixture.log").open("wb")
    fixture = subprocess.Popen(
        ["python3", "-m", "http.server", str(fixture_port), "--bind", "127.0.0.1", "-d", str(FIXTURES)],
        stdout=fixture_log,
        stderr=subprocess.STDOUT,
    )
    fixture_url = f"http://127.0.0.1:{fixture_port}/visual-dashboard.html"
    sentinel_log_path = output_dir / "lifecycle-2220-unrelated-sentinel.log"
    sentinel_process = None
    sentinel_log = None
    cases = []
    seed_session = None
    try:
        time.sleep(0.5)
        sentinel_profile = work / "profile-unrelated-sentinel"
        sentinel_process, sentinel_log_owned = launch_browser(
            binary, display, fixture_url, sentinel_profile, 1, sentinel_log_path
        )
        sentinel_log = sentinel_log_owned
        sentinel_children = wait_content_children(sentinel_process.pid, 1, timeout=20)
        sentinel_child_pid = sentinel_children[0].pid

        matrix = [
            (tabs, sig)
            for tabs in (1, 10, 50)
            for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGKILL)
        ]
        for tabs, sig in matrix:
            result, session_bytes = run_case(
                binary,
                display,
                fixture_url,
                output_dir,
                work,
                tabs,
                sig,
                seed_session,
                capture=(sig == signal.SIGTERM and tabs == 10),
            )
            result["unrelated_browser_parent_alive"] = process_alive(sentinel_process.pid)
            result["unrelated_browser_content_alive"] = process_alive(sentinel_child_pid)
            result["passed"] = bool(
                result["passed"]
                and result["unrelated_browser_parent_alive"]
                and result["unrelated_browser_content_alive"]
            )
            cases.append(result)
            if sig == signal.SIGTERM and tabs == 1 and session_bytes:
                seed_session = session_bytes
            print(
                f"{result['case']}: {'PASS' if result['passed'] else 'FAIL'} "
                f"children={result.get('content_pid_count_before')} "
                f"parent={result.get('parent_returncode')} "
                f"remaining={len(result.get('owned_content_remaining_after_timeout', []))}"
            )

        sentinel_survived = process_alive(sentinel_process.pid) and process_alive(sentinel_child_pid)
        report = {
            "binary": str(binary),
            "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
            "display": display,
            "fixture_url": fixture_url,
            "parent_timeout_seconds": PARENT_TIMEOUT,
            "forced_graceful_fallback_seconds": 8,
            "orphan_watchdog_interval_ms": 100,
            "unrelated_sentinel": {
                "parent_pid": sentinel_process.pid,
                "content_pid": sentinel_child_pid,
                "survived_matrix": sentinel_survived,
            },
            "sigkill_boundary": (
                "SIGKILL cannot be caught or run destructors; content children use orphan detection, "
                "and unsaved in-memory state can be lost. Existing session JSON is checked for corruption when present."
            ),
            "passed": all(case["passed"] for case in cases) and sentinel_survived,
            "cases": cases,
        }
        (output_dir / "lifecycle-2220.json").write_text(json.dumps(report, indent=2) + "\n")
        with (output_dir / "lifecycle-2220-summary.txt").open("w") as summary:
            summary.write(f"overall={'PASS' if report['passed'] else 'FAIL'}\n")
            for case in cases:
                summary.write(
                    f"{case['case']} passed={case['passed']} parent_rc={case.get('parent_returncode')} "
                    f"children_before={case.get('content_pid_count_before')} "
                    f"children_at_parent_exit={len(case.get('owned_content_alive_at_parent_exit', []))} "
                    f"children_remaining={len(case.get('owned_content_remaining_after_timeout', []))} "
                    f"group_sentinel_alive={case.get('group_sentinel_alive')} "
                    f"same_group={case.get('same_process_group_proven')} "
                    f"unrelated_alive={case.get('unrelated_browser_parent_alive')}/"
                    f"{case.get('unrelated_browser_content_alive')} "
                    f"session={case.get('session_status')}/{case.get('session_tab_count')} "
                    f"preexisting_preserved={case.get('preexisting_session_preserved')}\n"
                )
        if not report["passed"]:
            raise SystemExit(1)
    finally:
        if sentinel_process is not None and sentinel_process.poll() is None:
            try:
                os.kill(sentinel_process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                sentinel_process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                terminate_exact(sentinel_process)
        if sentinel_log is not None:
            sentinel_log.close()
        fixture.terminate()
        xvfb.terminate()
        for process in (fixture, xvfb):
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
        fixture_log.close()
        xvfb_log.close()
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
