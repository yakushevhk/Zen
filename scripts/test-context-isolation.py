#!/usr/bin/env python3
"""Controlled separate-profile contextual identity isolation validation."""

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


def window_geometry(display, window):
    result = xdotool(display, "getwindowgeometry", "--shell", window)
    values = {}
    for line in result.stdout.splitlines():
        if "=" in line:
            name, value = line.split("=", 1)
            values[name] = int(value)
    return values


def window_pid(display, window):
    result = run(["xprop", "-id", window, "_NET_WM_PID"], env=dict(os.environ, DISPLAY=display), check=False)
    try:
        return int(result.stdout.rsplit("=", 1)[-1].strip())
    except ValueError:
        return None


def click(display, window, rel_x, rel_y):
    geometry = window_geometry(display, window)
    x = geometry["X"] + rel_x
    y = geometry["Y"] + rel_y
    xdotool(display, "windowraise", window, check=False)
    xdotool(display, "mousemove", str(x), str(y))
    xdotool(display, "click", "1")
    time.sleep(0.25)


def key(display, window, chord):
    xdotool(display, "windowraise", window, check=False)
    xdotool(display, "key", "--window", window, chord)
    time.sleep(0.25)


def wait_owner_pid(profile_root, profile_name, timeout=15):
    return wait_lock_pid(profile_root / profile_name / "owner-primary.lock", timeout)


def wait_lock_pid(path, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            return int(path.read_text().strip())
        except (OSError, ValueError):
            time.sleep(0.1)
    raise TimeoutError(f"owner lock {path} was not observed")


def capture(display, window, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    result = run(
        ["import", "-window", window, str(path)],
        env=dict(os.environ, DISPLAY=display),
        check=False,
    )
    return result.returncode == 0 and path.exists() and path.stat().st_size > 0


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


def wait_path_missing(path, timeout=PARENT_TIMEOUT):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not path.exists():
            return True
        time.sleep(0.15)
    return False


def wait_pid_exit(pid, timeout=PARENT_TIMEOUT):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not psutil.pid_exists(pid):
            return True
        time.sleep(0.15)
    return not psutil.pid_exists(pid)


def read_events(path):
    if not path.exists():
        return []
    rows = []
    for line in path.read_text().splitlines():
        try:
            rows.append(json.loads(line))
        except json.JSONDecodeError:
            pass
    return rows


def beacons(path, mode=None, context=None):
    rows = [row for row in read_events(path) if row.get("event") == "beacon"]
    if mode is not None:
        rows = [row for row in rows if row.get("mode") == mode]
    if context is not None:
        rows = [row for row in rows if row.get("context") == context]
    return rows


def wait_beacon(path, mode, context, count=1, timeout=18):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        rows = beacons(path, mode, context)
        if len(rows) >= count:
            return rows[count - 1]
        time.sleep(0.15)
    raise TimeoutError(f"beacon mode={mode} context={context} count={count} not observed")


def cache_hits(path):
    return len([row for row in read_events(path) if row.get("event") == "cache"])


def copy_profile_snapshot(profile_root, name, output_dir, tag):
    root = profile_root / name / "engine"
    copied = []
    for file_name in ["cookie_jar.json", "localstorage.json", "auth_cache.json", "hsts_list.json"]:
        source = root / file_name
        if source.exists():
            destination = output_dir / f"context-{tag}-{name}-{file_name}"
            shutil.copy2(source, destination)
            copied.append(destination.name)
    tree = []
    if (profile_root / name).exists():
        for path in sorted((profile_root / name).rglob("*")):
            tree.append(str(path.relative_to(profile_root / name)) + ("/" if path.is_dir() else ""))
    (output_dir / f"context-{tag}-{name}-tree.txt").write_text("\n".join(tree) + "\n")
    return copied


def launch_page(binary, display, profile_root, output_dir, fixture_base, label, context, mode, extra_args=()):
    args = list(extra_args)
    if context not in {"default", "private"}:
        args.extend(["--context", context])
    url = f"{fixture_base}/context-{mode}.html?context={context}"
    process, log = launch(
        binary,
        display,
        profile_root,
        output_dir / f"context-{label}.log",
        [*args, url],
    )
    window = find_window(display, process.pid)
    return process, log, window, url


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target" / "release" / "zen"))
    parser.add_argument("--output-dir", default=str(ROOT / "target" / "context-isolation-evidence"))
    parser.add_argument("--report-only", action="store_true")
    args = parser.parse_args()
    binary = Path(args.binary).resolve()
    output_dir = Path(args.output_dir).resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    if not binary.exists():
        raise SystemExit(f"missing binary: {binary}")

    display = f":{175 + os.getpid() % 20}"
    xvfb_log = (output_dir / "context-xvfb.log").open("wb")
    xvfb = subprocess.Popen(
        ["Xvfb", display, "-screen", "0", "1500x900x24"],
        stdout=xvfb_log,
        stderr=subprocess.STDOUT,
    )
    fixture_port = free_port()
    state_file = output_dir / "context-state.jsonl"
    state_file.write_text("")
    fixture_log = (output_dir / "context-fixture.log").open("wb")
    fixture = subprocess.Popen(
        [
            "python3",
            "-u",
            "scripts/fixture_server.py",
            "--port",
            str(fixture_port),
            "--context-state-file",
            str(state_file),
        ],
        cwd=ROOT,
        stdout=fixture_log,
        stderr=subprocess.STDOUT,
    )
    fixture_base = f"http://127.0.0.1:{fixture_port}"
    profile_root = Path(tempfile.mkdtemp(prefix="zen-context-profiles-"))
    report = {
        "binary": str(binary),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "display": display,
        "fixture_base": fixture_base,
        "profile_root_transient": str(profile_root),
        "checks": {},
    }
    logs = []
    processes = []
    try:
        time.sleep(0.5)

        alpha_write, log, alpha_write_window, alpha_write_url = launch_page(
            binary, display, profile_root, output_dir, fixture_base, "alpha-write", "alpha", "write"
        )
        logs.append(log)
        processes.append(alpha_write)
        alpha_write_beacon = wait_beacon(state_file, "write", "alpha")
        alpha_write_owner = (profile_root / "context-alpha" / "owner-primary.lock").exists()
        alpha_write_capture = capture(display, alpha_write_window, output_dir / "context-alpha-write.png")
        click(display, alpha_write_window, 1248, 15)
        alpha_warning_capture = capture(display, alpha_write_window, output_dir / "context-alpha-warning-expanded.png")
        alpha_write_rc = stop_graceful(alpha_write)
        write_snapshots = copy_profile_snapshot(profile_root, "context-alpha", output_dir, "after-alpha-write")

        default_write, log, default_write_window, default_write_url = launch_page(
            binary, display, profile_root, output_dir, fixture_base, "default-write", "default", "write"
        )
        logs.append(log)
        processes.append(default_write)
        default_write_beacon = wait_beacon(state_file, "write", "default")
        default_write_owner = (profile_root / "default" / "owner-primary.lock").exists()
        default_write_capture = capture(display, default_write_window, output_dir / "context-default-write.png")
        default_write_rc = stop_graceful(default_write)
        copy_profile_snapshot(profile_root, "default", output_dir, "after-default-write")

        alpha_read, log, alpha_read_window, alpha_read_url = launch_page(
            binary, display, profile_root, output_dir, fixture_base, "alpha-read-restart", "alpha", "read"
        )
        logs.append(log)
        processes.append(alpha_read)
        alpha_restart_beacon = wait_beacon(state_file, "read", "alpha")
        alpha_active_during_default = alpha_read.poll() is None
        alpha_read_capture = capture(display, alpha_read_window, output_dir / "context-alpha-read-restart.png")

        default_read, log, default_read_window, default_read_url = launch_page(
            binary, display, profile_root, output_dir, fixture_base, "default-read-simultaneous", "default", "read"
        )
        logs.append(log)
        processes.append(default_read)
        default_restart_beacon = wait_beacon(state_file, "read", "default")
        simultaneous_active = alpha_read.poll() is None and default_read.poll() is None
        default_read_capture = capture(display, default_read_window, output_dir / "context-default-read-simultaneous.png")
        cache_total_after_simultaneous = cache_hits(state_file)
        default_read_rc = stop_graceful(default_read)
        alpha_read_rc = stop_graceful(alpha_read)
        copy_profile_snapshot(profile_root, "context-alpha", output_dir, "after-restart")
        copy_profile_snapshot(profile_root, "default", output_dir, "after-restart")

        shutil.rmtree(profile_root / "context-alpha")
        alpha_deleted, log, alpha_deleted_window, _ = launch_page(
            binary, display, profile_root, output_dir, fixture_base, "alpha-read-after-delete", "alpha", "read"
        )
        logs.append(log)
        processes.append(alpha_deleted)
        alpha_deleted_beacon = wait_beacon(state_file, "read", "alpha", count=2)
        alpha_deleted_capture = capture(display, alpha_deleted_window, output_dir / "context-alpha-read-after-delete.png")
        alpha_deleted_rc = stop_graceful(alpha_deleted)

        default_post_delete, log, default_post_window, _ = launch_page(
            binary, display, profile_root, output_dir, fixture_base, "default-read-after-alpha-delete", "default", "read"
        )
        logs.append(log)
        processes.append(default_post_delete)
        default_post_delete_beacon = wait_beacon(state_file, "read", "default", count=2)
        default_post_capture = capture(display, default_post_window, output_dir / "context-default-read-after-alpha-delete.png")
        default_post_rc = stop_graceful(default_post_delete)
        copy_profile_snapshot(profile_root, "default", output_dir, "after-alpha-delete")

        ui_parent, ui_log = launch(
            binary,
            display,
            profile_root,
            output_dir / "context-ui-parent.log",
            ["--blank"],
        )
        logs.append(ui_log)
        processes.append(ui_parent)
        ui_parent_window = find_window(display, ui_parent.pid)
        click(display, ui_parent_window, 18, 39)
        menu_capture = capture(display, ui_parent_window, output_dir / "context-menu-open.png")
        key(display, ui_parent_window, "Escape")
        key(display, ui_parent_window, "ctrl+alt+i")
        isolated_pid = wait_owner_pid(profile_root, "context-isolated")
        isolated_window = find_window(display, isolated_pid)
        isolated_capture = capture(display, isolated_window, output_dir / "context-ui-isolated-prototype.png")
        key(display, isolated_window, "ctrl+shift+n")
        secondary_lock = profile_root / "context-isolated" / "instances" / "window-1" / "owner.lock"
        isolated_secondary_pid = wait_lock_pid(secondary_lock)
        isolated_secondary_window = find_window(display, isolated_secondary_pid)
        isolated_secondary_capture = capture(
            display,
            isolated_secondary_window,
            output_dir / "context-ui-isolated-secondary-readonly.png",
        )
        ui_window_pids = {
            "ui_parent_expected": ui_parent.pid,
            "ui_parent_actual": window_pid(display, ui_parent_window),
            "isolated_expected": isolated_pid,
            "isolated_actual": window_pid(display, isolated_window),
            "secondary_expected": isolated_secondary_pid,
            "secondary_actual": window_pid(display, isolated_secondary_window),
        }
        # The children were spawned by the browser rather than by this harness; close
        # them directly by pid and then close the parent normally.
        try:
            os.kill(isolated_secondary_pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        isolated_secondary_lock_removed = wait_path_missing(secondary_lock)
        try:
            os.kill(isolated_pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        isolated_lock_removed = wait_path_missing(
            profile_root / "context-isolated" / "owner-primary.lock"
        )
        ui_parent_rc = stop_graceful(ui_parent)
        isolated_root_existed = (profile_root / "context-isolated").exists()
        isolated_secondary_exited = wait_pid_exit(isolated_secondary_pid, timeout=5)
        isolated_exited = wait_pid_exit(isolated_pid, timeout=5)

        shutil.rmtree(profile_root / "context-isolated", ignore_errors=True)
        before_private_dirs = set(Path("/tmp").glob("zen-private-*"))
        private_write, log, private_write_window, _ = launch_page(
            binary,
            display,
            profile_root,
            output_dir,
            fixture_base,
            "private-write",
            "private",
            "write",
            ["--private"],
        )
        logs.append(log)
        processes.append(private_write)
        private_write_beacon = wait_beacon(state_file, "write", "private")
        key(display, private_write_window, "ctrl+alt+i")
        time.sleep(0.75)
        private_isolated_action_blocked = not (profile_root / "context-isolated" / "owner-primary.lock").exists()
        private_write_capture = capture(display, private_write_window, output_dir / "context-private-write.png")
        private_write_rc = stop_graceful(private_write)

        private_read, log, private_read_window, _ = launch_page(
            binary,
            display,
            profile_root,
            output_dir,
            fixture_base,
            "private-read-restart",
            "private",
            "read",
            ["--private"],
        )
        logs.append(log)
        processes.append(private_read)
        private_read_beacon = wait_beacon(state_file, "read", "private")
        private_read_capture = capture(display, private_read_window, output_dir / "context-private-read-restart.png")
        private_read_rc = stop_graceful(private_read)
        new_private_dirs = sorted(str(path) for path in set(Path("/tmp").glob("zen-private-*")) - before_private_dirs)

        def has_cookie(row, value):
            return value in row.get("cookie", "")

        report.update({
            "write_urls": {"alpha": alpha_write_url, "default": default_write_url},
            "read_urls": {"alpha": alpha_read_url, "default": default_read_url},
            "captures": {
                "alpha_write": alpha_write_capture,
                "alpha_warning_expanded": alpha_warning_capture,
                "default_write": default_write_capture,
                "alpha_restart": alpha_read_capture,
                "default_simultaneous": default_read_capture,
                "alpha_deleted": alpha_deleted_capture,
                "default_after_delete": default_post_capture,
                "menu_open": menu_capture,
                "ui_isolated_prototype": isolated_capture,
                "ui_isolated_secondary_readonly": isolated_secondary_capture,
                "private_write": private_write_capture,
                "private_read": private_read_capture,
            },
            "returncodes": {
                "alpha_write": alpha_write_rc,
                "default_write": default_write_rc,
                "alpha_read": alpha_read_rc,
                "default_read": default_read_rc,
                "alpha_deleted": alpha_deleted_rc,
                "default_post_delete": default_post_rc,
                "ui_isolated_secondary_lock_removed": isolated_secondary_lock_removed,
                "ui_isolated_secondary_exited": isolated_secondary_exited,
                "ui_isolated_lock_removed": isolated_lock_removed,
                "ui_isolated_exited": isolated_exited,
                "ui_parent": ui_parent_rc,
                "private_write": private_write_rc,
                "private_read": private_read_rc,
            },
            "beacons": {
                "alpha_write": alpha_write_beacon,
                "default_write": default_write_beacon,
                "alpha_restart": alpha_restart_beacon,
                "default_simultaneous": default_restart_beacon,
                "alpha_deleted": alpha_deleted_beacon,
                "default_post_delete": default_post_delete_beacon,
                "private_write": private_write_beacon,
                "private_read": private_read_beacon,
            },
            "ui_window_pids": ui_window_pids,
            "owner_locks_seen": {
                "alpha_write": alpha_write_owner,
                "default_write": default_write_owner,
            },
            "alpha_active_during_default_launch": alpha_active_during_default,
            "simultaneous_read_processes_active": simultaneous_active,
            "cache_hits_after_simultaneous": cache_total_after_simultaneous,
            "new_private_dirs_remaining": new_private_dirs,
            "write_snapshots": write_snapshots,
        })
        checks = {
            "alpha_write_sentinel": alpha_write_beacon.get("local") == "alpha" and has_cookie(alpha_write_beacon, "zen_context_server=alpha"),
            "default_write_sentinel": default_write_beacon.get("local") == "default" and has_cookie(default_write_beacon, "zen_context_server=default"),
            "alpha_restart_persistence": alpha_restart_beacon.get("local") == "alpha" and has_cookie(alpha_restart_beacon, "zen_context_server=alpha"),
            "default_restart_persistence": default_restart_beacon.get("local") == "default" and has_cookie(default_restart_beacon, "zen_context_server=default"),
            "no_cross_context_localstorage": alpha_restart_beacon.get("local") != default_restart_beacon.get("local"),
            "no_cross_context_cookie_auth": has_cookie(alpha_restart_beacon, "zen_context_server=alpha") and has_cookie(default_restart_beacon, "zen_context_server=default"),
            "cache_not_shared_between_process_profiles": cache_total_after_simultaneous == 4 and alpha_restart_beacon.get("cache") != default_restart_beacon.get("cache") and alpha_restart_beacon.get("cache", "").startswith("cache-token-") and default_restart_beacon.get("cache", "").startswith("cache-token-"),
            "simultaneous_independent_processes": alpha_active_during_default and simultaneous_active,
            "owner_locks": alpha_write_owner and default_write_owner,
            "delete_context_scoped_reset": alpha_deleted_beacon.get("local") in {"null", ""} and not has_cookie(alpha_deleted_beacon, "zen_context_server=alpha"),
            "delete_context_preserves_default": default_post_delete_beacon.get("local") == "default" and has_cookie(default_post_delete_beacon, "zen_context_server=default"),
            "ui_menu_capture": menu_capture,
            "ui_keyboard_entrypoint": isolated_capture and isolated_lock_removed and isolated_exited and ui_parent_rc == 0 and isolated_root_existed,
            "context_new_window_stays_in_context_readonly": isolated_secondary_capture and isolated_secondary_lock_removed and isolated_secondary_exited and ui_window_pids["secondary_actual"] == isolated_secondary_pid,
            "private_isolated_action_blocked": private_isolated_action_blocked,
            "private_write_worked_in_memory": private_write_beacon.get("local") == "private" and has_cookie(private_write_beacon, "zen_context_server=private"),
            "private_restart_nonpersistence": private_read_beacon.get("local") in {"null", ""} and not has_cookie(private_read_beacon, "zen_context_server=private"),
            "private_dirs_removed": not new_private_dirs,
            "graceful_returncodes": all(report["returncodes"][key] == 0 for key in ["alpha_write", "default_write", "alpha_read", "default_read", "alpha_deleted", "default_post_delete", "private_write", "private_read"]),
            "captures_present": all(report["captures"].values()),
            "indexeddb_boundary_reported": all(row.get("idb") in {"unsupported", "yes", "alpha", "default", "private"} for row in report["beacons"].values()),
        }
        report["checks"] = checks
        report["indexeddb_unsupported_observed"] = any(row.get("idb") == "unsupported" for row in report["beacons"].values())
        report["passed"] = all(checks.values())
        (output_dir / "context-isolation-report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({"passed": report["passed"], "checks": checks}, indent=2))
        if not args.report_only and not report["passed"]:
            raise SystemExit(1)
    finally:
        for process in processes:
            if process.poll() is None:
                process.kill()
        for log in logs:
            if not log.closed:
                log.close()
        fixture.terminate()
        xvfb.terminate()
        for process in (fixture, xvfb):
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
        fixture_log.close()
        xvfb_log.close()
        shutil.rmtree(profile_root, ignore_errors=True)


if __name__ == "__main__":
    main()
