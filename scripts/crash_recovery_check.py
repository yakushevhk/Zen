#!/usr/bin/env python3
"""Renderer/process-failure regression checks for the Zen browser (display :98, loopback only).

Verifies the fail-closed process model:
1. kill -9 of a content process surfaces a crash for the owning tab instead of
   leaving a frozen page masquerading as live, and the browser chrome survives.
2. a normal tab close does NOT produce a crash report (no false positives).
3. a browser whose binary is removed after launch reports a user-visible crash
   when a new content process cannot be spawned, instead of hanging silently.
"""
import os, shutil, signal, subprocess, sys, time
from pathlib import Path

DISPLAY = os.environ.get('ZEN_DISPLAY', ':98')
BIN = os.environ.get('ZEN_BIN', str(Path(__file__).resolve().parent.parent / 'target/release/zen'))
FIX = 'http://127.0.0.1:8123'
results = []

def run_browser(home, binary=BIN, args=None, extra_env=None, wait=8):
    env = dict(os.environ)
    env.update({'DISPLAY': DISPLAY, 'HOME': home, 'XDG_RUNTIME_DIR': '/run/user/1000',
                'RUST_LOG': 'zen_ui=info'})
    if extra_env: env.update(extra_env)
    log = open(f'{home}-browser.log', 'w')
    proc = subprocess.Popen([binary] + (args or []), stdout=log,
                            stderr=subprocess.STDOUT, env=env, start_new_session=True)
    time.sleep(wait)
    return proc

def stop(proc):
    if proc.poll() is not None: return
    try: os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError: return
    try: proc.wait(timeout=5)
    except subprocess.TimeoutExpired: pass

def content_pids(browser_pid):
    out = subprocess.run(['pgrep', '-f', 'content-process'], capture_output=True, text=True)
    return [int(x) for x in out.stdout.split() if x.strip().isdigit()]

def log_text(home):
    try: return open(f'{home}-browser.log').read()
    except Exception: return ''

def wait_log(home, needle, timeout=15):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if needle in log_text(home): return True
        time.sleep(0.5)
    return False

def check(name, cond, detail=''):
    results.append((name, bool(cond), detail))
    print(f"{'PASS' if cond else 'FAIL'} {name} {detail}", flush=True)

def xdo(*args):
    subprocess.run(['xdotool'] + list(args), env=dict(os.environ, DISPLAY=DISPLAY),
                   capture_output=True)

# --- 1. kill -9 of the content process surfaces a crash, chrome survives
home = '/tmp/crash-killed'
shutil.rmtree(home, ignore_errors=True)
os.makedirs(home, exist_ok=True)
proc = run_browser(home, args=[f'{FIX}/browser-test.html'])
pids = content_pids(proc.pid)
check('content process exists before kill', len(pids) >= 1, f'pids={pids}')
if pids:
    os.kill(pids[0], signal.SIGKILL)
    crashed = wait_log(home, 'crashed', timeout=15)
    check('kill -9 surfaces tab crash', crashed,
          'no crash in log' if not crashed else 'crash reported')
    check('browser chrome survives renderer kill', proc.poll() is None)
    unexpected = 'content process exited unexpectedly' in log_text(home)
    check('crash reason attributes process exit', unexpected)
stop(proc)

# --- 2. clean tab close does not report a crash (false-positive guard)
home = '/tmp/crash-clean'
shutil.rmtree(home, ignore_errors=True)
os.makedirs(home, exist_ok=True)
proc = run_browser(home, args=[f'{FIX}/second.html'])
xdo('key', 'ctrl+t')
time.sleep(2)
xdo('key', 'ctrl+w')
time.sleep(3)
text = log_text(home)
check('clean close has no crash report', 'crashed' not in text,
      'false positive' if 'crashed' in text else '')
stop(proc)

# --- 3. missing executable: spawn failure is user-visible, not a silent hang
home = '/tmp/crash-spawn'
shutil.rmtree(home, ignore_errors=True)
os.makedirs(home, exist_ok=True)
probe = '/tmp/zenprobe-bin'
shutil.copy(BIN, probe)
proc = run_browser(home, binary=probe, args=[f'{FIX}/second.html'])
os.remove(probe)
xdo('key', 'ctrl+t')  # new tab requires a fresh content process spawn
time.sleep(2)
spawn_reported = wait_log(home, 'crashed', timeout=15)
check('missing executable spawn failure surfaces crash', spawn_reported,
      'silent hang' if not spawn_reported else 'crash reported')
check('browser chrome survives spawn failure', proc.poll() is None)
stop(proc)

failed = [n for n, ok, _ in results if not ok]
print(f"crash matrix: {len(results) - len(failed)}/{len(results)} passed")
sys.exit(1 if failed else 0)
