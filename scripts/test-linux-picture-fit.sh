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
drag 396 847 316 797 corner
drag 316 750 356 750 edge
drag 240 746 440 746 moved
"$binary" --export-print "$book" "$scratch/moved.pdf" | grep '^1 pages,'
if cmp -s "$out/fit.pdf" "$scratch/moved.pdf"; then echo "Picture did not move" >&2; exit 1; fi
xdotool key --delay 250 ctrl+z ctrl+z ctrl+z ctrl+s
sleep .8
"$binary" --inspect "$book" >"$scratch/restored.json"
"$binary" --export-print "$book" "$scratch/restored.pdf" | grep '^1 pages,'
cmp "$out/fit.pdf" "$scratch/restored.pdf"
# Resize the restored picture via the ribbon and retain its original aspect.
move 285 765
xdotool click 1
sleep .5
move 385 80
xdotool click 1 key ctrl+a
xdotool type --delay 100 '25.4mm'
move 492 80
xdotool click 1 key --delay 150 ctrl+a BackSpace Return
sleep .5
xdotool key ctrl+s
sleep .8
"$binary" --inspect "$book" >"$scratch/metric.json"
"$binary" --export-print "$book" "$scratch/metric.pdf" | grep '^1 pages,'
if cmp -s "$out/fit.pdf" "$scratch/metric.pdf"; then echo 'Size unchanged in print' >&2; exit 1; fi
# Change both quantity and price on the working copy after sizing the logo.
edit_cell() {
    move 62 167
    xdotool click 1 key ctrl+a
    xdotool type --delay 80 "$1"
    xdotool key Return
    sleep .4
    xdotool type --delay 100 "$2"
    xdotool key Return
    sleep .5
}
edit_cell C14 5
edit_cell E14 14400
xdotool key ctrl+s
sleep .9
"$binary" --inspect "$book" >"$scratch/edited.json"
"$binary" --export-print "$book" "$scratch/edited.pdf" | grep '^1 pages,'
python3 - "$scratch" "$out" <<'PY'
import json, pathlib, runpy, sys
root, out = map(pathlib.Path, sys.argv[1:])
def sheet(version):
    return json.loads((root / (version+".json")).read_text())["content"]["Sheets"][0]
before, after = sheet("metric"), sheet("edited")
for key in ("pictures", "print", "merges", "heights", "widths"):
    assert before[key] == after[key], key
for ref, cell in before["cells"].items():
    new = after["cells"][ref]
    assert cell["style"] == new["style"], ref
    assert new["input"] == {"C14":"5", "E14":"14400"}.get(ref, cell["input"]), ref
assert after["cells"]["F14"]["value"] == "72000"
assert after["cells"]["C9"]["value"] == "156200"
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
def printed_picture(path):
    ops = list(commands(path))
    assert ops[1] == b"0 0 595.28 841.89", ops[1]
    index, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0]=="picture"]
    assert ops[index][3] is not None, "transparency missing"
    matrix = ops[index-1].split()
    assert matrix[-1] == b"cm"
    return ops[index], list(map(float, matrix[:-1])), "".join(x for x in ops if isinstance(x,str))
original, _, _ = printed_picture(out / "fit.pdf")
logo, matrix, text = printed_picture(root / "edited.pdf")
assert logo == original
assert matrix[:4] == [72,0,0,45], matrix
assert "¥156,200" in text and "14,40072,000" in text, text
print("A4 estimate: 156,200 yen, 25.4 mm transparent image, styles and formulas verified.")
def anchor(version):
    sheet=json.loads((pathlib.Path(sys.argv[1])/(version+".json")).read_text())["content"]["Sheets"][0]
    assert len(sheet["pictures"])==1
    assert any(c["value"]=="143000" for c in sheet["cells"].values())
    return sheet["pictures"][0]["anchor"]["OneCell"]
initial,corner,edge,moved,restored=map(anchor,("initial","corner","edge","moved","restored"))
print(initial,corner,edge,moved)
assert initial==restored
metric=anchor("metric")
assert metric["from"]==initial["from"]
assert abs(metric["width"]-72)<.01 and abs(metric["height"]-45)<.01,metric
assert initial["from"]==corner["from"]==edge["from"]
assert abs(initial["width"]-60-corner["width"])<0.01
assert abs(initial["width"]/initial["height"]-corner["width"]/corner["height"])<0.001
assert abs(edge["width"]-corner["width"]-30)<0.01
assert edge["height"]==corner["height"]
assert moved["from"]["column"]>edge["from"]["column"]
assert (moved["width"],moved["height"])==(edge["width"],edge["height"])
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    cp "$book" "$scratch/unedited-logo.xlsx"
fi
# Apply Japanese percentage inputs to the saved estimate in the isolated display.
xdotool key ctrl+Home
sleep .6
move 205 728
xdotool click 1
sleep .6
effect() {
    move "$1" "$2"
    printf '%s' "$3" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    xdotool click 1 key --delay 180 ctrl+a ctrl+v Return
    sleep .6
    xdotool key ctrl+s
    sleep .9
    "$binary" --export-print "$book" "$scratch/$4.pdf" | grep '^1 pages,'
}
effect 1025 68 '２５．５％' alpha
effect 1190 49 '２０％、−１５．５％' light
"$binary" --inspect "$book" >"$scratch/effects.json"
python3 - "$book" "$scratch" <<'PY'
import json, pathlib, runpy, sys, zipfile
root = pathlib.Path(sys.argv[2])
def cells(name):
    return json.loads((root / (name + ".json")).read_text())["content"]["Sheets"][0]["cells"]
assert cells("edited") == cells("effects"), "picture editing changed cell data"
from xml.etree import ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    drawing, = [ET.fromstring(book.read(name)) for name in book.namelist()
                if name.startswith("xl/drawings/") and name.endswith(".xml")]
    opacity = drawing.find(".//{*}alphaModFix")
    assert opacity is not None and opacity.get("amt") == "74500", "incorrect opacity"
    lum = drawing.find(".//{*}lum")
    assert lum is not None and (lum.get("bright"), lum.get("contrast")) == ("20000", "-15500")
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
def logo(name):
    ops = list(commands(pathlib.Path(sys.argv[2]) / (name + ".pdf")))
    image, = [op for op in ops if isinstance(op, tuple) and op[0] == "picture"]
    return image
before, alpha, light = map(logo, ("edited", "alpha", "light"))
assert before[3] != alpha[3] and alpha[3] == light[3]
assert alpha[2] != light[2]
print("Japanese image percentages verified in XLSX and PDF.")
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$scratch/unedited-logo.xlsx" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
