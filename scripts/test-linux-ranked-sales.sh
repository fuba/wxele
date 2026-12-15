#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/ranked-sales.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
labels = ["地域", "売上", "東 1位", "東 2位", "東 3位", "上位合計"]
rows = ['<row r="1">' + ''.join(
    f'<c r="{col}1" s="1" t="inlineStr"><is><t>{label}</t></is></c>'
    for col, label in zip("ABCDEF", labels)) + '</row>']
for i, region in enumerate("東西東西東", 2):
    row = (f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>{region}</t></is></c>'
           f'<c r="B{i}"><v>{(i-1)*100}</v></c>')
    if i == 2:
        # Deliberately stale caches. Both formulas must follow the edited input.
        row += ('<c r="C2"><f>IFERROR(_xlfn.AGGREGATE(14,6,B2:B6/(A2:A6="東"),{1,2,3}),0)</f><v>123</v></c>'
                '<c r="F2"><f>SUM(_xlfn.ANCHORARRAY(C2))</f><v>123</v></c>')
    rows.append(row + '</row>')
with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as out:
    for part in src.namelist():
        data = src.read(part)
        if part == "xl/worksheets/wxele-sheet1.xml":
            data = ('<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                    '<sheetFormatPr defaultRowHeight="23" defaultColWidth="14"/>'
                    '<sheetData>' + ''.join(rows) + '</sheetData></worksheet>').encode()
        out.writestr(part, data)
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool key --delay 160 ctrl+Home Right Down 7 0 0 Return
sleep .5
xdotool key ctrl+s
sleep 1.2
"$1" --inspect "$book" >"$scratch/sales.json"
python3 - "$book" "$scratch/sales.json" <<'PY'
import json, sys, zipfile, xml.etree.ElementTree as ET
cells = json.load(open(sys.argv[2], encoding="utf8"))["content"]["Sheets"][0]["cells"]
with zipfile.ZipFile(sys.argv[1]) as z:
    root = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
    stored = {c.get("r"): c for c in root.findall(".//{*}c")}
    assert stored["C2"].get("cm") and stored["C2"].find("{*}f").get("ref") == "C2:E2"
    for key, amount in zip(("B2","C2","D2","E2","F2"),("700","700","500","300","1500")):
        print(key, cells[key]["display"], stored[key].findtext("{*}v"))
        assert cells[key]["display"] == stored[key].findtext("{*}v") == amount
PY
if [[ -n ${2:-} ]]; then
    mkdir -p "$2"
    test ! -e "$2/ranked-sales.xlsx"
    test ! -e "$2/ranked-sales-stale.xlsx"
    cp -- "$book" "$2/ranked-sales.xlsx"
    # Change only the input, leaving the old spill and dependent sum in the file.
    python3 - "$book" "$2/ranked-sales-stale.xlsx" <<'PY'
import sys, zipfile, re
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], "x", zipfile.ZIP_DEFLATED) as dst:
    for part in src.namelist():
        data = src.read(part)
        if part == "xl/worksheets/wxele-sheet1.xml":
            data, count = re.subn(rb'(<c [^>]*r="B2"[^>]*><v>)700(</v>)', rb'\g<1>900\g<2>', data)
            assert count == 1
        dst.writestr(part, data)
PY
fi
ISOLATED
