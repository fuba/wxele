#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '日付,品名\n令和6年2月1日,鉛筆\n2024/3/1,手帳\n2024-02-29 23:59,ノート\n2025/2/1,定規\n' > "$scratch/items.csv"
"$binary" --open "$scratch/items.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool click "${3:-1}"
    sleep 0.45
}
xdotool key --delay 140 ctrl+Home Down shift+Down shift+Down shift+Down
sleep 0.4
click 825 63
click 85 186 3
click 140 309
click 338 202
click 145 410
check_visible() {
    click 225 215
    xdotool key --delay 130 "$@" ctrl+c
    sleep 0.4
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf '%s\n' "$actual"
}
check_visible shift+Down
test "$actual" = $'鉛筆\nノート'
# The first row is a label, not a date. Toggle it without changing the month.
click 395 78
check_visible shift+Down shift+Down
test "$actual" = $'品名\n鉛筆\nノート'
click 395 78
check_visible shift+Down
test "$actual" = $'鉛筆\nノート'
# Reopen with the current month checked and add March.
click 85 186 3
click 140 309
click 145 376
click 145 443
click 145 376
check_visible shift+Down shift+Down
test "$actual" = $'鉛筆\n手帳\nノート'
ISOLATED
