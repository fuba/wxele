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
offset=0
if [[ ${2:-} == single ]]; then
    xdotool mousemove --window "$window" 1383 15 click 1
    sleep .6
    offset=56
fi
# Resize from the bottom-right corner, then use only the left edge.
xdotool mousemove --window "$window" 700 "$((370-offset))" click 1
sleep .6
# Check the actual X11 raster. Successful hit-testing alone does not prove that
# the cell and chart images have not painted over the grips and new outline.
check_overlay() {
    python3 - "$window" "$1" "$offset" <<'PY'
import ctypes as c, sys
x=c.CDLL("libX11.so.6")
x.XOpenDisplay.restype=c.c_void_p
x.XGetImage.restype=c.c_void_p
d=c.c_void_p(x.XOpenDisplay(None))
im=c.c_void_p(x.XGetImage(d,int(sys.argv[1]),0,0,1460,940,-1,2))
assert im.value
def green(a,b):
    v=x.XGetPixel(im,a,b-int(sys.argv[3]))
    return (v>>16)&255 < 60 and 105 < (v>>8)&255 < 175 and 75 < v&255 < 145
if sys.argv[2]=="handles":
    for a in [669,882,1096]:
        for b in [241,388,534]:
            if (a,b)==(882,388): continue
            pixels=sum(green(a+i,b+j) for i in range(-6,7) for j in range(-6,7))
            assert pixels>=48, (a,b,pixels)
else:
    assert sum(green(a,b) for a in range(1172,1180) for b in range(400,500))>=90
x.XDestroyImage(im)
x.XCloseDisplay(d)
PY
}
check_overlay handles
resize() {
    xdotool mousemove --window "$window" "$1" "$(( $2 - offset ))"
    sleep .25
    xdotool mousedown 1
    sleep .2
    xdotool mousemove --window "$window" "$3" "$(( $4 - offset ))"
    sleep .35
    if [[ "$5" == corner ]]; then check_overlay preview; fi
    xdotool mouseup 1
    sleep .4
    xdotool key ctrl+s
    sleep .6
    snapshot "$5"
}
resize 1096 534 1176 574 corner
resize 669 408 749 408 side
xdotool key --delay 260 ctrl+z ctrl+z ctrl+s
sleep .7
snapshot restored
cmp "$scratch/initial.pdf" "$scratch/restored.pdf"
for mode in cancel move; do
    xdotool mousemove --window "$window" 700 "$((370-offset))" click 1
    sleep .6
    xdotool mousemove --window "$window" 700 "$((380-offset))"
    sleep .25
    xdotool mousedown 1
    sleep .2
    xdotool mousemove --window "$window" 820 "$((460-offset))"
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
corner=anchor("corner")
side=anchor("side")
print("Resize",corner,side)
assert corner["from"]==original["from"]
assert (corner["width"],corner["height"])==(380,250)
assert (side["width"],side["height"])==(320,250)
assert side["from"]["row"]==original["from"]["row"]
assert side["from"]["x_offset"]==60
assert original==anchor("restored")
moved=anchor("move")
print(original,moved)
for axis in ("row","column"):
    assert moved["from"][axis]>original["from"][axis]
for size in ("width","height"):
    assert moved[size]==original[size]
PY
if (( offset )); then
# Select the restored chart and change only the title from the single row.
xdotool mousemove --window "$window" 700 "$((370-offset))" click 1
sleep .6
xdotool mousemove --window "$window" 104 62 click 1
xdotool key --delay 100 ctrl+a
printf '月次の売上比較' | xclip -selection clipboard -silent 2>"$scratch/paste.log"
xdotool key ctrl+v
sleep .4
xdotool mousemove --window "$window" 302 60 click 1
sleep .5
xdotool key ctrl+s
sleep .8
snapshot title
python3 - "$scratch/title.json" <<'PY'
import json,sys
chart=json.load(open(sys.argv[1]))["content"]["Sheets"][0]["charts"][0]
print(chart["title"], chart["range"])
assert chart["title"]=="月次の売上比較" and chart["range"]=="A2:D4"
PY
fi
ISOLATED
