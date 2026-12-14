#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '商品,金額,,控え\n鉛筆,50,,X\n手帳,300,,Y\n消しゴム,80,,Z\n合計,430,,W\n' >"$scratch/input.csv"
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
    click 165 269
    xdotool key --delay 150 ctrl+a ctrl+c
    sleep 0.4
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf '%s\n' "$actual"
    test "$actual" = "$1"
}
original=$'商品\t金額\n鉛筆\t50\n手帳\t300\n消しゴム\t80\n合計\t430'
check "$original"
click 165 269
click 144 71
click 110 62
check $'商品\t金額\n手帳\t300\n消しゴム\t80\n鉛筆\t50\n合計\t430'
xdotool key ctrl+z
sleep 0.4
check "$original"
# Rotate inside the same block. Copying must still include every cell.
click 165 269
xdotool key --delay 180 ctrl+a ctrl+period ctrl+c
sleep 0.4
test "$(timeout 3 xclip -selection clipboard -o)" = "$original"
xdotool key --delay 180 ctrl+period ctrl+BackSpace shift+BackSpace ctrl+c
sleep 0.4
actual=$(timeout 3 xclip -selection clipboard -o)
echo "Bottom right: $actual"
test "$actual" = "430"
# A single-column range has two distinct corners.
xdotool key --delay 180 ctrl+Home shift+Down shift+Down ctrl+period shift+BackSpace ctrl+c
sleep 0.4
actual=$(timeout 3 xclip -selection clipboard -o)
echo "Bottom left: $actual"
test "$actual" = "手帳"
ISOLATED
