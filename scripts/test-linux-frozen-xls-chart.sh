#!/usr/bin/env bash
set -euo pipefail

# Keep simulated input and clipboard operations on a dedicated X server.
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    # Some versions of xvfb-run combine stdout and stderr.
    exec xvfb-run --auto-servernum --server-args='-screen 0 1600x1000x24 -nolisten tcp' \
        bash -c 'exec 2>&3 3>&-; source "$1" "${@:2}"' wxele-gui-test "$0" "$@" 3>&2
fi

binary=$1
sample=$2
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config"
export XDG_STATE_HOME="$scratch/state"
export ICED_BACKEND=tiny-skia
unset WAYLAND_DISPLAY
book="$scratch/frozen.xls"
cp -- "$sample" "$book"

"$binary" --export-print "$book" "$scratch/before.pdf" >&2
"$binary" --export-print "$book" "$scratch/before-chart.pdf" --chart 1 >&2
"$binary" --export-print "$book" "$scratch/before-chart-sheet.pdf" --include-sheet Chart1 >&2

"$binary" --open "$book" --ribbon '表示' >&2 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15s xdotool search --sync --onlyvisible --pid "$app")
xdotool windowsize --sync "$window" 960 600
xdotool windowfocus --sync "$window"
sleep .6

# Freeze the first row, then scroll far enough to expose only part of the chart.
xdotool key ctrl+Home Down
sleep .2
xdotool mousemove --window "$window" 810 85 click 1
sleep .25
xdotool mousemove --window "$window" 510 480 click --repeat 2 5
sleep .35
xdotool mousemove --window "$window" 80 274 click 1
sleep .25
xdotool key ctrl+s
sleep .5

"$binary" --export-print "$book" "$scratch/frozen.pdf" >&2
"$binary" --export-print "$book" "$scratch/frozen-chart.pdf" --chart 1 >&2
cmp "$scratch/before.pdf" "$scratch/frozen.pdf"
cmp "$scratch/before-chart.pdf" "$scratch/frozen-chart.pdf"

printf '['
"$binary" --inspect "$book"
printf ','

# Select the chart in the scrolling rows and apply a new title from its ribbon.
xdotool mousemove --window "$window" 200 310 click 1
sleep .3
xdotool mousemove --window "$window" 120 85 click 1
xdotool key ctrl+a
xdotool type --clearmodifiers 'Frozen chart regression'
xdotool mousemove --window "$window" 340 85 click 1
sleep .25
xdotool key ctrl+s
sleep .5
"$binary" --inspect "$book"
printf ','

"$binary" --export-print "$book" "$scratch/edited-chart.pdf" --chart 1 >&2

# Removing the embedded chart must save back to XLS without removing Chart1.
xdotool mousemove --window "$window" 200 310 click 1
sleep .3
xdotool key Delete
sleep .25
xdotool key ctrl+s
sleep .5
"$binary" --export-print "$book" "$scratch/after-chart-sheet.pdf" --include-sheet Chart1 >&2
cmp "$scratch/before-chart-sheet.pdf" "$scratch/after-chart-sheet.pdf"
"$binary" --inspect "$book"
printf ','
xdotool key ctrl+z
sleep .25
xdotool key ctrl+s
sleep .5
"$binary" --export-print "$book" "$scratch/restored-chart.pdf" --chart 1 >&2
cmp "$scratch/edited-chart.pdf" "$scratch/restored-chart.pdf"
"$binary" --inspect "$book"
printf ','
xdotool key ctrl+y
sleep .25
xdotool key ctrl+s
sleep .5
"$binary" --inspect "$book"
printf ']\n'
