#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
seq 1 1200 > "$scratch/rows.csv"
"$1" --open "$scratch/rows.csv" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
# Read the name box so that a whole-row drag never copies a huge rectangle.
if [[ ${2:-} == horizontal-page ]]; then
    read_address() {
        printf pending | xclip -selection clipboard
        xdotool mousemove --window "$window" 62 167 click 1 sleep .3 key --delay 130 ctrl+a ctrl+c
        sleep .4
        timeout 4 xclip -selection clipboard -o
        xdotool key Escape
        sleep .3
    }
    for width in 1460 1060; do
        xdotool windowsize --sync "$window" "$width" 940
        sleep .6
        xdotool key --delay 180 ctrl+Home Right Down alt+Page_Down
        sleep .5
        cell=$(read_address)
        echo "$width page right $cell"
        [[ $cell =~ ^([C-Z]|[A-Z]{2})2$ ]]
        if [[ $width == 1460 ]]; then wide=$cell; else [[ $cell != "$wide" ]]; fi
        xdotool key --delay 180 ctrl+Home Right Down alt+Page_Down alt+shift+Page_Up
        sleep .5
        selection=$(read_address)
        echo "$width extend left $selection"
        [[ $selection == "B2:$cell" || $selection == "$cell:B2" ]]
        xdotool key --delay 180 ctrl+Home Right Down alt+Page_Down alt+Page_Up
        sleep .5
        [[ $(read_address) == B2 ]]
    done
    exit 0
fi
for mode in down rows right columns; do
    case "$mode" in
        down)    start=(80 252);  via=(80 400);  edge=(80 931);   pattern='^A2:A([0-9]+)$' ;;
        rows)    start=(28 252);  via=(28 400);  edge=(28 931);   pattern='^2:([0-9]+)$' ;;
        right)   start=(165 252); via=(400 252); edge=(1455 252); pattern='^B2:([A-Z]+)2$' ;;
        columns) start=(165 201); via=(400 201); edge=(1455 201); pattern='^B:([A-Z]+)$' ;;
    esac
    for duration in 0.35 4 0.35; do
        xdotool key ctrl+Home
        sleep .45
        xdotool mousemove --window "$window" "${start[@]}" mousedown 1 sleep .2 \
            mousemove --window "$window" "${via[@]}" sleep .15 \
            mousemove --window "$window" "${edge[@]}"
        sleep "$duration"
        xdotool mouseup 1
        sleep .5
        printf pending | xclip -selection clipboard
        xdotool mousemove --window "$window" 62 167 click 1 sleep .3 key --delay 130 ctrl+a ctrl+c
        sleep .5
        address=$(timeout 4 xclip -selection clipboard -o)
        echo "$mode $duration $address"
        [[ $address =~ $pattern ]]
        last=${BASH_REMATCH[1]}
        minimum=27
        if [[ $mode == right || $mode == columns ]]; then
            last=$(python3 - "$last" <<'PYTHON'
import sys
n = 0
for letter in sys.argv[1]:
    n = 26 * n + ord(letter) - 64
print(n)
PYTHON
)
            minimum=17
        fi
        if [[ $duration == 4 ]]; then
            (( last > 90 ))
        else
            (( last >= minimum && last <= 40 ))
        fi
        xdotool key Escape
        sleep .3
    done
done
ISOLATED
