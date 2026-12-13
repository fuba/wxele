#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/shapes.xlsx"
if [[ ${2:-} == textbox ]]; then
    python3 - "$book" <<'PY'
import sys,zipfile
with zipfile.ZipFile("examples/図形レイアウト.xlsx") as source, zipfile.ZipFile(sys.argv[1],"w") as out:
    for name in source.namelist():
        data=source.read(name)
        if name=="xl/drawings/wxele-drawing0.xml":
            data=data.replace(b"<xdr:cNvSpPr/>",b'<xdr:cNvSpPr txBox="1"/>',1)
            data=data.replace(b'prst="roundRect"',b'prst="rect"',1)
        out.writestr(name,data)
PY
else
    cp examples/図形レイアウト.xlsx "$book"
fi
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
}
snapshot initial
offset=0
if [[ ${2:-} == single ]]; then
    xdotool mousemove --window "$window" 1383 15 click 1
    sleep .6
    offset=56
fi
xdotool mousemove --window "$window" 144 "$((310-offset))" click 1
sleep .7
drag() {
    xdotool mousemove --window "$window" "$1" "$(( $2 - offset ))"
    sleep .25
    xdotool mousedown 1
    sleep .2
    xdotool mousemove --window "$window" "$3" "$(( $4 - offset ))"
    sleep .4
    xdotool mouseup 1
    sleep .4
    save_changed_workbook "$book"
    snapshot "$5"
}
# Change the two dimensions independently, then move the multilingual shape.
drag 311 374 331 406 corner
drag 331 330 291 330 side
drag 160 317 200 357 move
cp "$book" "$scratch/moved.xlsx"
xdotool key --delay 300 ctrl+z ctrl+z ctrl+z
save_changed_workbook "$book"
snapshot restored
python3 - "$scratch" "${2:-shape}" <<'PY'
import json, pathlib, sys, zipfile, xml.etree.ElementTree as ET
root = pathlib.Path(sys.argv[1])
def shapes(version):
    return json.loads((root/(version+".json")).read_text())["content"]["Sheets"][0]["shapes"]
if sys.argv[2]=="textbox":
    with zipfile.ZipFile(root/"moved.xlsx") as book:
        drawing=ET.fromstring(book.read("xl/drawings/wxele-drawing0.xml"))
        assert drawing.find(".//{*}cNvSpPr").get("txBox") in ("1","true")
initial = shapes("initial")
for mode, expected in [
    ("corner", (20,30,195,114)),
    ("side", (20,30,165,114)),
    ("move", (50,60,165,114)),
    ("restored", (20,30,180,90)),
]:
    saved = shapes(mode)
    assert len(saved)==len(initial)
    for a,b in zip(initial,saved):
        for key in ("name","geometry","rotation","fill","stroke","text"):
            assert a.get(key)==b.get(key), (mode,key,a["name"])
    assert all(a["anchor"]==b["anchor"] for a,b in zip(initial[1:],saved[1:]))
    anchor = saved[0]["anchor"]["Absolute"]
    actual = tuple(anchor[key] for key in ("x","y","width","height"))
    print(mode,actual)
    assert actual==expected
assert (root/"initial.pdf").read_bytes() != (root/"move.pdf").read_bytes()
assert (root/"initial.pdf").read_bytes() == (root/"restored.pdf").read_bytes()
PY
ISOLATED
