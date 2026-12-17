#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
# Optional second argument: a new directory for cross-platform replay.
replay=${2:-}
if [[ -n $replay ]]; then mkdir -- "$replay"; fi
book="$scratch/saved-result.xlsx"
python3 -B scripts/chart_columns_fixture.py "$book"
"$1" --open "$book" --ribbon 挿入 &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1400 850
sleep 1
# Third argument "headers" includes the first row in both selections.
start=250
if [[ ${3:-} == headers || ${3:-} == raw ]]; then start=230; fi
drag() {
    xdotool mousemove --window "$window" "$1" "$start" sleep .3 mousedown 1 sleep .3 \
        mousemove --window "$window" "$2" 290 sleep .4 mouseup 1 sleep .3
}
drag 205 267
xdotool keydown ctrl sleep .3
drag 76 76
xdotool keyup ctrl sleep .3
click() {
    xdotool mousemove --window "$window" "$1" "$2" sleep .3 click 1 sleep .5
}
# Use selected areas, then insert the default column chart.
click 940 56
if [[ ${3:-} == raw ]]; then click 1140 46; fi
click 1010 66
xdotool sleep .6 key ctrl+s sleep 1
"$1" --export-print "$book" "$scratch/chart.pdf"
python3 -B scripts/chart_columns_fixture.py "$book" "$scratch/chart.pdf" "${3:-plain}"
if [[ -n $replay ]]; then cp "$book" "$scratch/chart.pdf" "$replay/"; fi
ISOLATED
