#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/chart.xlsx"
cp examples/グラフ配置.xlsx "$book"
"$binary" --open "$book" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
snapshot() {
    "$binary" --inspect "$book" >"$scratch/$1.json"
    "$binary" --export-print "$book" "$scratch/$1.pdf"
    "$binary" --export-print "$book" "$scratch/$1-chart.pdf" --chart 1
}
snapshot initial
for mode in cancel move; do
    xdotool mousemove --window "$window" 700 370 click 1
    sleep .6
    xdotool mousemove --window "$window" 700 380
    sleep .25
    xdotool mousedown 1
    sleep .2
    xdotool mousemove --window "$window" 820 460
    sleep .3
    if [[ $mode == cancel ]]; then xdotool key Escape; sleep .3; fi
    xdotool mouseup 1
    sleep .4
    xdotool key ctrl+s
    sleep .6
    snapshot "$mode"
done
xdotool key --delay 180 ctrl+z ctrl+s
sleep .8
snapshot undo
cmp "$scratch/initial.pdf" "$scratch/cancel.pdf"
cmp "$scratch/initial.pdf" "$scratch/undo.pdf"
cmp "$scratch/initial-chart.pdf" "$scratch/move-chart.pdf"
if cmp -s "$scratch/initial.pdf" "$scratch/move.pdf"; then echo "Chart did not move" >&2; exit 1; fi
python3 - "$scratch" <<'PY'
import json,pathlib,sys
def anchor(version):
    data=json.loads((pathlib.Path(sys.argv[1])/(version+".json")).read_text())
    return data["content"]["Sheets"][0]["charts"][0]["anchor"]["OneCell"]
original=anchor("initial")
assert original==anchor("cancel")==anchor("undo")
moved=anchor("move")
print(original,moved)
for axis in ("row","column"):
    assert moved["from"][axis]>original["from"][axis]
for size in ("width","height"):
    assert moved[size]==original[size]
PY
ISOLATED
