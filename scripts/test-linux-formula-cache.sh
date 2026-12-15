#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/saved-result.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
rels = "http://schemas.openxmlformats.org/package/2006/relationships"
with zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as z:
    z.writestr('[Content_Types].xml', '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
    <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>''')
    z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
    z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
    z.writestr('xl/workbook.xml', f'<workbook xmlns="{s}" xmlns:r="{r}"><sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets></workbook>')
    rows = ('<row r="1"><c r="A1"><v>2</v></c>'
            '<c r="B1"><f ca="1">_xlfn.WXELEFUTURE(A1)</f><v>1250.00</v></c>'
            '<c r="C1"><f>A1*B1</f><v>2500</v></c>'
            '<c r="D1" t="str"><f>_xludf.PriceLabel(A1)</f><v>=東京😀</v></c></row>')
    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}"><sheetData>{rows}</sheetData></worksheet>')
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1440 900
sleep 1
xdotool key --delay 180 ctrl+Home 3 Return
sleep 0.6
xdotool key ctrl+s
sleep 1.2
"$1" --inspect "$book" > "$scratch/result.json"
python3 - "$book" "$scratch/result.json" <<'PY'
import json, sys, zipfile, xml.etree.ElementTree as ET
cells = json.load(open(sys.argv[2], encoding="utf8"))["content"]["Sheets"][0]["cells"]
print({k: v["display"] for k, v in cells.items()})
with zipfile.ZipFile(sys.argv[1]) as z:
    root = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
    row = {c.get("r"): c for c in root.findall(".//{*}c")}
    assert row["B1"].find("{*}f").get("ca") == "1"
    assert row["B1"].findtext("{*}v") == "1250.00"
    assert row["D1"].get("t") == "str"
    assert row["D1"].findtext("{*}v") == "=東京😀"
    assert row["C1"].findtext("{*}v") == "3750"
assert cells["B1"]["input"] == "=_xlfn.WXELEFUTURE(A1)"
assert cells["D1"]["display"] == "=東京😀"
assert cells["C1"]["display"] == "3750"
PY
ISOLATED
