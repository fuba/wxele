#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
for number in {1..48}; do printf "Item%02d,東京%d\n" "$number" "$number"; done >"$scratch/input.csv"
"$1" --open "$scratch/input.csv" --ribbon ホーム &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 850
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click "${3:-1}"
    sleep 0.45
}
check() {
    click "$1" 225
    xdotool key ctrl+c
    sleep 0.35
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Expected $2, copied $result"
    test "$result" = "$2"
}
open_filter() {
    click "$1" 199 3
    click "$(($1 + 55))" 322
}
open_filter 85
xdotool type --delay 90 'item47'
sleep 0.45
xdotool key Return
sleep 0.5
check 85 Item47
check 165 東京47
# Dismiss a query without changing the active filter.
open_filter 85
xdotool type --delay 90 '22'
xdotool key Escape
sleep 0.5
check 85 Item47
open_filter 85
printf 'Item32' | xclip -selection clipboard
sleep 0.25
xdotool key ctrl+v
sleep 0.5
click 140 424
check 85 Item32
check 165 東京32
# Search a second column with Japanese text and preserve the first filter.
open_filter 165
printf '東京32' | xclip -selection clipboard
sleep 0.25
xdotool key ctrl+v
sleep 0.5
xdotool key Return
sleep 0.45
check 85 Item32
check 165 東京32
ISOLATED
