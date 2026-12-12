#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '氏名,住所\nやまだ,大阪\nｱｵｷ,東京\nあおき,京都\n' >"$scratch/input.csv"
"$1" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 960 600
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.4
}
check() {
    xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right ctrl+c
    sleep 0.4
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf '%s\n' "$actual"
    test "$actual" = "$1"
}
original=$'氏名\t住所\nやまだ\t大阪\nｱｵｷ\t東京\nあおき\t京都'
check "$original"
click 236 71
click 236 92
click 152 63
check $'氏名\t住所\nｱｵｷ\t東京\nあおき\t京都\nやまだ\t大阪'
xdotool key ctrl+z
sleep 0.4
check "$original"
# Descending by name, ascending by address within matching readings.
click 280 49
xdotool key ctrl+a
xdotool type --delay 100 'A,+B'
sleep 0.4
click 202 62
check $'氏名\t住所\nやまだ\t大阪\nあおき\t京都\nｱｵｷ\t東京'
xdotool key ctrl+z
sleep 0.4
check "$original"
ISOLATED
