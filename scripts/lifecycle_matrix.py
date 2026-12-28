#!/usr/bin/env python3
"""Synthetic lifecycle matrix for the Zen browser (display :98, loopback only)."""
import json, os, shutil, signal, subprocess, sys, time, uuid
from pathlib import Path

DISPLAY = os.environ.get('ZEN_DISPLAY', ':98')
BIN = os.environ.get('ZEN_BIN', str(Path(__file__).resolve().parent.parent / 'target/release/zen'))
FIX = 'http://127.0.0.1:8123'
results = []

def run_browser(home, args=None, extra_env=None, wait=9):
    env = dict(os.environ)
    env.update({'DISPLAY': DISPLAY, 'HOME': home, 'XDG_RUNTIME_DIR': '/run/user/1000',
                'RUST_LOG': 'zen_ui=info'})
    if extra_env: env.update(extra_env)
    log = open(f'{home}-browser.log', 'w')
    cmd = [BIN] + (args or [])
    proc = subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT, env=env,
                            start_new_session=True)
    time.sleep(wait)
    return proc

def stop(proc, hard=False):
    if proc.poll() is not None: return
    try:
        os.killpg(proc.pid, signal.SIGKILL if hard else signal.SIGTERM)
    except ProcessLookupError: return
    try: proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try: os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        proc.wait(timeout=5)

def procs():
    r = subprocess.run(['pgrep','-fc','target/release/zen'], capture_output=True, text=True)
    return int(r.stdout.strip() or 0) if r.returncode == 0 else 0

def session(home):
    p = os.path.join(home, '.local/share/zen-rust-browser/default/session.json')
    try: return json.load(open(p))
    except Exception: return None

def seed(home, n, urls=None):
    p = os.path.join(home, '.local/share/zen-rust-browser/default/session.json')
    os.makedirs(os.path.dirname(p), exist_ok=True)
    ws = str(uuid.uuid4())
    tabs = []
    for i in range(n):
        u = (urls[i] if urls and i < len(urls) else f'{FIX}/second.html')
        tabs.append({"id": str(uuid.uuid4()), "workspace": ws, "url": u, "title": f"t{i}",
            "favicon": None, "pinned": False, "essential": False, "group": None,
            "private": False, "load": "Complete", "lifecycle": "loaded", "zoom": 1.0})
    d = {"workspaces": [{"id": ws, "name": "Default", "icon": "folder", "color": "#7f9f88", "container": None}],
         "tabs": tabs, "active_tab": tabs[0]['id'] if tabs else None, "tab_groups": [],
         "active_workspace": ws, "closed": [], "bookmarks": [], "history": [], "downloads": [],
         "split_groups": [],
         "settings": {'theme': 'Dark', 'compact': 'Off', 'sidebar_right': False,
            'glance_trigger': 'AltClick', 'camera': 'Ask', 'microphone': 'Ask',
            'geolocation': 'Ask', 'notifications': 'Ask',
            'search_engine': 'https://duckduckgo.com/?q=%s', 'restore_session': True,
            'ctrl_tab_recent': False, 'permission_overrides': {}, 'sidebar_width': 244.0,
            'hibernate_inactive_tabs': False}}
    json.dump(d, open(p, 'w'))

def check(name, cond, detail=''):
    results.append((name, bool(cond), detail))
    print(f"{'PASS' if cond else 'FAIL'} {name} {detail}", flush=True)

def xdo(*args):
    subprocess.run(['xdotool'] + list(args), env=dict(os.environ, DISPLAY=DISPLAY),
                   capture_output=True)

# --- scenario: zero-tab session launches and stays usable
home = '/tmp/mx-zero'
shutil.rmtree(home, ignore_errors=True)
seed(home, 0)
proc = run_browser(home, [f'{FIX}/second.html'])
s = session(home)
check('zero-tabs-seed launches with cli tab', proc.poll() is None and s is not None)
stop(proc)

# --- scenario: tab counts scale (process count tracks live tabs) hibernate off
for n in (1, 5, 20):
    home = f'/tmp/mx-{n}'
    shutil.rmtree(home, ignore_errors=True)
    seed(home, n)
    proc = run_browser(home, wait=9 + n)
    # lazy restore: only active tab live at startup
    pc = procs()
    s = session(home)
    sus = sum(1 for t in (s or {}).get('tabs', []) if t.get('lifecycle') == 'suspended') if s else 0
    check(f'{n}-tabs lazy restore', pc <= 3 and sus >= n - 1, f'procs={pc} suspended={sus}/{n}')
    stop(proc)

# --- scenario: rapid activation of many tabs does not crash or corrupt
home = '/tmp/mx-rapid'
shutil.rmtree(home, ignore_errors=True)
seed(home, 6)
proc = run_browser(home)
for y in (246, 280, 316, 352, 246, 316, 280):
    xdo('mousemove', '100', str(y)); time.sleep(0.15); xdo('click', '1'); time.sleep(0.35)
time.sleep(3)
check('rapid activation survives', proc.poll() is None)
s = session(home)
check('rapid activation session valid', s is not None and len(s.get('tabs', [])) == 6)
stop(proc)

# --- scenario: same-url restart keeps suspended lifecycle + scroll entries
home = '/tmp/mx-restart'
shutil.rmtree(home, ignore_errors=True)
seed(home, 3)
proc = run_browser(home)
stop(proc)
proc = run_browser(home)
s = session(home)
sus = sum(1 for t in (s or {}).get('tabs', []) if t.get('lifecycle') == 'suspended') if s else 0
check('same-url restart lazy', sus >= 2 and proc.poll() is None, f'suspended={sus}')
stop(proc)

# --- scenario: unwritable session dir -> save fails, dirty retained, no clean shutdown mark
home = '/tmp/mx-ro'
shutil.rmtree(home, ignore_errors=True)
seed(home, 2)
proc = run_browser(home)
stop(proc)
sdir = os.path.join(home, '.local/share/zen-rust-browser/default')
os.chmod(sdir, 0o500)
proc = run_browser(home)
time.sleep(2)
# trigger state change: activate a row -> dirty -> save attempts fail
xdo('mousemove', '100', '280'); time.sleep(0.3); xdo('click', '1'); time.sleep(8)
logtxt = open(f'{home}-browser.log').read() if os.path.exists(f'{home}-browser.log') else ''
# quit: clean shutdown marker must NOT be written because saves fail
xdo('key', 'ctrl+shift+w'); time.sleep(3)
os.chmod(sdir, 0o700)
marker = os.path.join(sdir, 'clean-shutdown')
# the marker file means "shutdown was NOT clean": it is written at startup and
# removed only after a successful final save; removal must fail/stay skipped here.
check('unwritable save keeps crash marker', os.path.exists(marker),
      f'marker_exists={os.path.exists(marker)}')
if proc.poll() is None: stop(proc, hard=True)

print('---')
fails = [r for r in results if not r[1]]
print(f'matrix: {len(results) - len(fails)}/{len(results)} pass')
sys.exit(1 if fails else 0)
