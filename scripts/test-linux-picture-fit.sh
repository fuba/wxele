#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" IMAGE_PATH="$PWD/examples/透過画像.png"
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$IMAGE_PATH"
PICKER
chmod +x "$scratch/zenity"
out=${2:-$scratch}
mkdir -p "$out"
book="$scratch/fit.xlsx"
cp examples/見積書.xlsx "$book"
"$1" --open "$book" --ribbon 挿入 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
move() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
}
move 180 727
xdotool mousedown 1
move 440 835
xdotool mouseup 1
move 650 65
xdotool click 1
sleep 1
xdotool key ctrl+s
sleep 1
"$1" --inspect "$book" >"$scratch/check.json"
grep -Fq '透過画像.png' "$scratch/check.json"
grep -Fq '"value": "143000"' "$scratch/check.json"
"$1" --render "$book" "$out/fit.png" --print-layout
"$1" --export-print "$book" "$out/fit.pdf" | grep '^1 pages,'
ISOLATED
