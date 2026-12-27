#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
archive="${1:-zen-rust-linux-x86_64.tar.xz}"
work="$(mktemp -d /tmp/zen-package-smoke.XXXXXX)"
display=":$((70 + RANDOM % 20))"
xvfb_pid=""
app_pid=""
server_pid=""
cleanup() {
  if [[ -n "$app_pid" ]]; then
    kill "$app_pid" 2>/dev/null || true
    for _ in $(seq 1 50); do
      kill -0 "$app_pid" 2>/dev/null || break
      sleep 0.1
    done
    kill -KILL "$app_pid" 2>/dev/null || true
  fi
  [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null || true
  [[ -n "$xvfb_pid" ]] && kill "$xvfb_pid" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
mkdir -p "$work/profile"
tar -C "$work" -xf "$archive"
binary="$work/zen-rust-linux-x86_64/zen"
test -x "$binary"
cmp "$binary" target/release/zen >/dev/null
test -s "$work/zen-rust-linux-x86_64/CHANGELOG.md"
test -s "$work/zen-rust-linux-x86_64/docs/FINAL-TRACE-1228.md"
test -s "$work/zen-rust-linux-x86_64/docs/RELEASE-AUDIT-1228.md"
test -s "$work/zen-rust-linux-x86_64/docs/DEPENDENCY-LICENSES.md"
python3 -m http.server 8173 --bind 127.0.0.1 -d fixtures >"$work/server.log" 2>&1 &
server_pid=$!
Xvfb "$display" -screen 0 1200x820x24 >"$work/xvfb.log" 2>&1 &
xvfb_pid=$!
sleep 1
DISPLAY="$display" ZEN_BROWSER_PROFILE_ROOT="$work/profile" setsid "$binary" \
  "http://127.0.0.1:8173/visual-dashboard.html" >"$work/app.log" 2>&1 &
app_pid=$!
window=""
for _ in $(seq 1 100); do
  window="$(DISPLAY="$display" xdotool search --onlyvisible --name 'Zen Rust' 2>/dev/null | head -1 || true)"
  [[ -n "$window" ]] && break
  kill -0 "$app_pid" 2>/dev/null || { cat "$work/app.log"; exit 1; }
  sleep 0.2
done
[[ -n "$window" ]]
sleep 4
mkdir -p target/package-smoke
DISPLAY="$display" import -window "$window" target/package-smoke/extracted-release.png
test -s target/package-smoke/extracted-release.png
echo "package smoke passed: window=$window screenshot=target/package-smoke/extracted-release.png"
