#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/spill.xlsx"
python3 -B - "$book" <<'PY'
import sys, zipfile

with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], "x") as out:
    for part in src.namelist():
        data = src.read(part)
        if part == "xl/workbook.xml":
            area = """<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">_xlfn.ANCHORARRAY('売上集計'!$G$2)</definedName></definedNames>"""
            data = data.replace(b"</sheets>", b"</sheets>" + area.encode())
        elif part == "xl/worksheets/wxele-sheet1.xml":
            data = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData><row r="1"><c r="A1"><v>3</v></c></row>
<row r="2"><c r="G2"><f>_xlfn.SEQUENCE(A1,2,101)</f></c></row>
<row r="9"><c r="I9" t="inlineStr"><is><t>非公開</t></is></c></row></sheetData></worksheet>"""
        out.writestr(part, data)
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
for n in 4 2; do
    xdotool key --delay 160 ctrl+Home "$n" Return
    sleep .5
    xdotool key ctrl+s sleep 1
    pdf="$scratch/$n.pdf"
    "$1" --export-print "$book" "$pdf"
    python3 -B - "$book" "$pdf" "$n" <<'PY'
from pathlib import Path
import runpy, sys, zipfile
from xml.etree import ElementTree as ET

book, pdf, rows = sys.argv[1:]
rows = int(rows)
with zipfile.ZipFile(book) as z:
    workbook = ET.fromstring(z.read("xl/workbook.xml"))
    area = workbook.findtext(".//{*}definedName[@name='_xlnm.Print_Area']")
    assert area == "_xlfn.ANCHORARRAY('売上集計'!$G$2)", area
    sheet = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
    formula = sheet.find(".//{*}c[@r='G2']/{*}f")
    assert formula.get("ref") == f"G2:H{rows + 1}", formula.attrib
page, = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(pdf))
text = "".join(op for op in page if isinstance(op, str))
assert text == "".join(str(i) for i in range(101, 101 + rows * 2)), text
print(area, formula.get("ref"), text)
PY
done
ISOLATED
