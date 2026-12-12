#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
original=$2
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/商品一覧.xlsx"
cp -- "$original" "$book"
"$binary" --open "$book" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
edit_save() {
    xdotool key ctrl+Home
    sleep 0.2
    xdotool type --delay 70 "$1"
    xdotool key Return
    sleep 0.25
    xdotool key ctrl+s
    sleep 0.8
}
edit_save First
backups=("$XDG_STATE_HOME"/wxele/previous/*.xlsx)
[[ ${#backups[@]} == 1 ]]
cmp "$original" "${backups[0]}"
"$binary" --inspect "$book" > "$scratch/first"
grep -Fq '"input": "First"' "$scratch/first"
cp "$book" "$scratch/first.xlsx"
edit_save Second
cmp "$scratch/first.xlsx" "${backups[0]}"
"$binary" --inspect "$book" > "$scratch/second"
grep -Fq '"input": "Second"' "$scratch/second"
echo "Confirmed two successive versions byte for byte."
xdotool key ctrl+s
sleep 0.8
cmp "$scratch/first.xlsx" "${backups[0]}"
cp "$original" "$book"
edit_save Third
cmp "$original" "$book"
cmp "$scratch/first.xlsx" "${backups[0]}"
grep -q Third "$XDG_STATE_HOME/wxele/session.json"
echo "External update, unsaved work and previous version all preserved."
xdotool mousemove --window "$window" 239 18 click 1
sleep 0.5
xdotool mousemove --window "$window" 590 85 click 1
sleep 0.6
xdotool getwindowname "$window" | grep -F '読み取り専用'
cmp "$scratch/first.xlsx" "${backups[0]}"
echo 'Opened the previous version in a read-only tab.'
ISOLATED
