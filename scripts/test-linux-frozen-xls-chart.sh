#!/usr/bin/env bash
set -euo pipefail

# Keep simulated input and clipboard operations on a dedicated X server.
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    # Some versions of xvfb-run combine stdout and stderr.
    exec xvfb-run --auto-servernum --server-args='-screen 0 1600x1000x24 -nolisten tcp' \
        bash -c 'exec 2>&3 3>&-; source "$1" "${@:2}"' wxele-gui-test "$0" "$@" 3>&2
fi

binary=$1
sample=${2:-research/compatibility-fixtures/apache-poi/SimpleScatterChart.xls}
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config"
export XDG_STATE_HOME="$scratch/state"
# At 960x600 the default chart ribbon takes one row. Also verify the
# expanded ribbon with the same document and pointer movement distances.
offset=56
if [[ ${3:-} == expanded ]]; then
    mkdir -p "$XDG_STATE_HOME/wxele"
    printf false > "$XDG_STATE_HOME/wxele/sheet-home-single-row"
    offset=0
fi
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
xdotool mousemove --window "$window" 510 480 click --repeat 4 --delay 130 5
sleep .35
xdotool mousemove --window "$window" 80 205 click 1
sleep .25
xdotool key ctrl+s
sleep .5

"$binary" --export-print "$book" "$scratch/frozen.pdf" >&2
"$binary" --export-print "$book" "$scratch/frozen-chart.pdf" --chart 1 >&2
cmp "$scratch/before.pdf" "$scratch/frozen.pdf"
cmp "$scratch/before-chart.pdf" "$scratch/frozen-chart.pdf"

exec 4>&1 >"$scratch/states.json"
printf '['

"$binary" --inspect "$book"
printf ','

# Select the chart in the scrolling rows and apply a new title from its ribbon.
xdotool mousemove --window "$window" 200 310 click 1
sleep .3
xdotool mousemove --window "$window" 120 66 click 1
xdotool key ctrl+a
xdotool type --clearmodifiers 'Frozen chart regression'
xdotool mousemove --window "$window" 340 65 click 1
sleep .25
xdotool key ctrl+s
sleep .5
"$binary" --inspect "$book"
printf ','

"$binary" --export-print "$book" "$scratch/edited-chart.pdf" --chart 1 >&2

# Resize from the lower-right corner while the top edge is clipped.
xdotool mousemove --window "$window" 515 "$((338 - offset))"
sleep .25
xdotool mousedown 1
sleep .2
xdotool mousemove --window "$window" 615 "$((378 - offset))"
sleep .4
xdotool mouseup 1
sleep .4
xdotool key ctrl+s
sleep .6
"$binary" --inspect "$book" >"$scratch/resized.json"
xdotool key --delay 250 ctrl+z ctrl+s
sleep .6
xdotool mousemove --window "$window" 200 "$((310 - offset))" click 1
sleep .5
# Move the partly visible chart in a frozen worksheet. One undo must restore it.
xdotool mousemove --window "$window" 200 "$((310 - offset))"
sleep .25
xdotool mousedown 1
sleep .2
xdotool mousemove --window "$window" 300 "$((350 - offset))"
sleep .4
xdotool mouseup 1
sleep .4
xdotool key ctrl+s
sleep .6
"$binary" --inspect "$book" >"$scratch/moved.json"
xdotool key ctrl+z
sleep .4
xdotool key ctrl+s
sleep .6
"$binary" --inspect "$book" >"$scratch/undone.json"

# Removing the embedded chart must save back to XLS without removing Chart1.
xdotool mousemove --window "$window" 200 "$((310 - offset))" click 1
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

exec 1>&4 4>&-
python3 - "$scratch" <<'PY'
import json,sys,pathlib
root=pathlib.Path(sys.argv[1])
def sheets(book):
    return book["content"]["Sheets"]
states=json.loads((root/"states.json").read_text())
saved,edited,deleted,restored,redone=[sheets(book)[0] for book in states]
for book in states:
    first,second=sheets(book)
    assert first["frozen_panes"]==[1,0] and first["view_origin"]==[14,1]
    assert len(second["charts"])==1
assert saved["active_cell"]==[1,1]
assert len(saved["charts"])==1
assert edited["charts"][0]["title"]==restored["charts"][0]["title"]=="Frozen chart regression"
assert not deleted["charts"] and not redone["charts"]
def chart(name):
    return sheets(json.loads((root/name).read_text()))[0]["charts"][0]
original=edited["charts"][0]["anchor"]
resized=chart("resized.json")["anchor"]["TwoCell"]
assert resized["from"]==original["TwoCell"]["from"]
for axis in ("row","column"):
    assert resized["to"][axis]>original["TwoCell"]["to"][axis], resized
moved=chart("moved.json")["anchor"]
assert moved!=original, moved
assert chart("undone.json")["anchor"]==original
for edge in ("from","to"):
    assert moved["TwoCell"][edge]["column"]>original["TwoCell"][edge]["column"]
PY
if [[ -n ${2:-} ]]; then cat "$scratch/states.json"; fi
