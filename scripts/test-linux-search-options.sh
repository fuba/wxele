#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
python3 - "$scratch/names.xlsx" <<'PY'
import sys, zipfile
sheet = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Tokyo</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Tokyo2</t></is></c></row>
<row r="3"><c r="A3" t="str"><f>"Tokyo"</f><v>Tokyo</v></c></row>
<row r="4"><c r="A4" t="str"><f>"Tokyo2"</f><v>Tokyo2</v></c></row>
</sheetData></worksheet>"""
with zipfile.ZipFile("examples/売上集計.xlsx") as source, zipfile.ZipFile(sys.argv[1],"w") as dest:
    for name in source.namelist():
        dest.writestr(name, sheet if name == "xl/worksheets/wxele-sheet1.xml" else source.read(name))
PY
"$binary" --open "$scratch/names.xlsx" --ribbon 検索と置換 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1100 720
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool click 1
    sleep 0.45
}
field() {
    click "$1" 67
    xdotool key ctrl+a
    xdotool type --delay 80 "$2"
    sleep 0.3
}
field 95 Tokyo
field 340 Kyoto
click 713 67
click 795 67
click 660 67
# Partial replacement now touches only A2. A3 and A4 contain formulas.
click 713 67
field 340 Osaka
click 570 67
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/names.xlsx" >"$scratch/names.json"
python3 - "$scratch/names.json" <<'PY'
import json,sys
cells=json.load(open(sys.argv[1],encoding="utf8"))["content"]["Sheets"][0]["cells"]
actual=[cells[f"A{i}"]["input"] for i in range(1,5)]
print(actual)
assert actual==["Kyoto","Osaka2",'="Tokyo"','="Tokyo2"']
PY
ISOLATED
