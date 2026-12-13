#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" IMAGE_PATH="$PWD/examples/透過画像.png"
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$IMAGE_PATH"
PICKER
chmod +x "$scratch/zenity"
out=${2:-$scratch}
mkdir -p "$out"
book="$scratch/fit.xlsx"
cp examples/見積書.xlsx "$book"
"$1" --open "$book" --ribbon 挿入 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
move() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
}
move 180 727
xdotool mousedown 1
move 440 835
xdotool mouseup 1
move 700 65
xdotool click 1
sleep 1
xdotool key ctrl+s
sleep 1
"$1" --inspect "$book" >"$scratch/check.json"
grep -Fq '透過画像.png' "$scratch/check.json"
grep -Fq '"value": "143000"' "$scratch/check.json"
"$1" --render "$book" "$out/fit.png" --print-layout
"$1" --export-print "$book" "$out/fit.pdf" | grep '^1 pages,'
cp "$scratch/check.json" "$scratch/initial.json"
drag() {
    move "$1" "$2"
    xdotool mousedown 1
    sleep .25
    move "$3" "$4"
    xdotool mouseup 1
    sleep .4
    xdotool key ctrl+s
    sleep .7
    "$binary" --inspect "$book" >"$scratch/$5.json"
}
binary=$1
drag 396 841 316 791 corner
drag 316 744 356 744 edge
drag 240 740 440 740 moved
"$binary" --export-print "$book" "$scratch/moved.pdf" | grep '^1 pages,'
if cmp -s "$out/fit.pdf" "$scratch/moved.pdf"; then echo "Picture did not move" >&2; exit 1; fi
xdotool key --delay 250 ctrl+z ctrl+z ctrl+z ctrl+s
sleep .8
"$binary" --inspect "$book" >"$scratch/restored.json"
"$binary" --export-print "$book" "$scratch/restored.pdf" | grep '^1 pages,'
cmp "$out/fit.pdf" "$scratch/restored.pdf"
python3 - "$scratch" <<'PY'
import json, pathlib, sys
def anchor(version):
    sheet=json.loads((pathlib.Path(sys.argv[1])/(version+".json")).read_text())["content"]["Sheets"][0]
    assert len(sheet["pictures"])==1
    assert any(c["value"]=="143000" for c in sheet["cells"].values())
    return sheet["pictures"][0]["anchor"]["OneCell"]
initial,corner,edge,moved,restored=map(anchor,("initial","corner","edge","moved","restored"))
print(initial,corner,edge,moved)
assert initial==restored
assert initial["from"]==corner["from"]==edge["from"]
assert abs(initial["width"]-60-corner["width"])<0.01
assert abs(initial["width"]/initial["height"]-corner["width"]/corner["height"])<0.001
assert abs(edge["width"]-corner["width"]-30)<0.01
assert edge["height"]==corner["height"]
assert moved["from"]["column"]>edge["from"]["column"]
assert (moved["width"],moved["height"])==(edge["width"],edge["height"])
PY
ISOLATED
