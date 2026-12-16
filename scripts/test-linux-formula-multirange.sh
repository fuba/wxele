#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf "地域,担当,売上,集計\n東京,佐藤,100,\n大阪,佐藤,200,\n東京,山田,300,\n東京,佐藤,400,\n" >"$scratch/input.csv"
"$1" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 960 600
sleep 1
xdotool key --delay 120 ctrl+Home Right Right Right Down F2
sleep 0.45
paste() {
    printf '%s' "$1" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep 0.15
    xdotool key ctrl+v
    sleep 0.4
}
# X11 selection ownership can change after the key event completes.
# Wait for the exact payload without repeating any editing or copy command.
expect_copy() {
    local expected=$1 actual='' attempt
    for attempt in {1..25}; do
        sleep 0.12
        actual=$(timeout 1 xclip -selection clipboard -o 2>/dev/null) || continue
        if [[ "$actual" == "$expected" ]]; then
            printf 'Copied %s\n' "$actual"
            return 0
        fi
    done
    printf 'Expected %s, copied %s\n' "$expected" "$actual" >&2
    return 1
}
# D2 starts in edit mode. Pick C2, lock it, then append C4:C5.
paste '=SUM('
xdotool mousemove --window "$window" 257 196 sleep .3 click 1 sleep .5
xdotool key F4 sleep .4
xdotool keydown ctrl sleep .3 mousemove --window "$window" 257 245 sleep .3 mousedown 1
sleep .4
xdotool mousemove --window "$window" 257 270 sleep .4 mouseup 1 sleep .3 keyup ctrl
sleep .5
paste ')'
xdotool key --delay 150 Return Up ctrl+c
expect_copy 800
xdotool key --delay 150 F2 ctrl+a ctrl+c
expect_copy '=SUM($C$2,C4:C5)'
ISOLATED
