#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/docs/evidence/gui-demo.mp4}"
URL="${ZEN_DEMO_URL:-http://127.0.0.1:8123/browser-test.html}"
PROFILE="$(mktemp -d /tmp/zen-record-profile-XXXXXX)"
export DISPLAY="${DISPLAY:-:0}"
export ZEN_BROWSER_PROFILE_ROOT="$PROFILE"
"$ROOT/target/release/zen" "$URL" >/tmp/zen-record-browser.log 2>&1 &
APP=$!
cleanup() {
  kill "$FFPID" 2>/dev/null || true
  kill "$APP" 2>/dev/null || true
  rm -rf "$PROFILE"
}
trap cleanup EXIT
for _ in $(seq 1 200); do
  WID="$(xdotool search --onlyvisible --pid "$APP" 2>/dev/null | head -1 || true)"
  [ -n "$WID" ] && break
  sleep 0.05
done
[ -n "${WID:-}" ] || { echo "browser window did not appear" >&2; exit 1; }
sleep 2
eval "$(xdotool getwindowgeometry --shell "$WID")"
mkdir -p "$(dirname "$OUT")"
SCREEN_SIZE="$(xrandr | awk '/\*/ { print $1; exit }')"
ffmpeg -hide_banner -loglevel error -y \
  -f x11grab -video_size "$SCREEN_SIZE" -framerate 15 -i "$DISPLAY" \
  -t 28 -vf "crop=$WIDTH:$HEIGHT:$X:$Y,scale=1280:-2" -pix_fmt yuv420p "$OUT" &
FFPID=$!
sleep 1
xdotool windowactivate "$WID"
# Form typing and submit. Coordinates are relative to the controlled fixture in a 1280x820 window.
xdotool mousemove $((X+390)) $((Y+300)) click 1
sleep 0.2
xdotool type 'recorded GUI input'
sleep 0.3
xdotool mousemove $((X+380)) $((Y+330)) click 1
sleep 1
# Native select control.
xdotool mousemove $((X+390)) $((Y+480)) click 1
sleep 1
# Address bar select-all replacement and navigation.
xdotool key ctrl+l
sleep 0.2
xdotool type 'http://127.0.0.1:8123/second.html'
xdotool key Return
sleep 2
# Move focus out of the address input before browser-chrome shortcuts.
xdotool mousemove $((X+640)) $((Y+450)) click 1
sleep 0.3
# Command palette and theme switching.
xdotool key ctrl+shift+p
sleep 1
xdotool key Escape
sleep 0.4
xdotool mousemove $((X+640)) $((Y+450)) click 1
sleep 0.2
xdotool key ctrl+shift+d
sleep 1
# Open a second tab and split horizontally.
xdotool key ctrl+t
sleep 0.8
xdotool key ctrl+l
sleep 0.2
xdotool type "$URL"
xdotool key Return
sleep 1.5
xdotool mousemove $((X+640)) $((Y+450)) click 1
sleep 0.2
xdotool key alt+ctrl+h
sleep 3
# Drag the divider slightly.
xdotool mousemove $((X+780)) $((Y+500))
xdotool mousedown 1
xdotool mousemove $((X+700)) $((Y+500))
xdotool mouseup 1
sleep 2
# Close the browser cleanly.
xdotool key ctrl+q
sleep 2
wait "$FFPID" 2>/dev/null || true
echo "$OUT"
