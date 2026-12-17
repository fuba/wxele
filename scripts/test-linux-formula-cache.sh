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
            '<c r="D1" t="str"><f>_xludf.PriceLabel(A1)</f><v>=東京😀</v></c>'
            '<c r="E1"><f t="array" ref="E1:E2">A1:A2*10</f><v>20</v></c>'
            '<c r="F1"><f t="shared" si="1" ref="F1:F2">A1*$B$1</f><v>2500</v></c>'
            '<c r="G1"><f>SUM(F1:F2)</f><v>7500</v></c>'
            '<c r="H1"><f>SUM(E1:E2)</f><v>60</v></c>'
            '<c r="I1"><f>_xlfn.AGGREGATE(9,3,A1:A5)</f><v>6</v></c>'
            '<c r="J1"><f>_xlfn.AGGREGATE(14,6,A1:A5,2)</f><v>6</v></c>'
            '<c r="K1"><f>LARGE(A1:A2,_xlfn.SEQUENCE(1,A1-1))</f><v>4</v></c></row>'
            '<row r="2"><c r="A2"><v>4</v></c><c r="E2"><v>40</v></c>'
            '<c r="F2"><f t="shared" si="1"/><v>5000</v></c></row>'
            '<row r="3"><c r="A3" t="e"><f>1/0</f><v>#DIV/0!</v></c>'
            '<c r="B3"><f>_xlfn.LET(_xlpm.qty,A1,_xlpm.qty*2)</f><v>4</v></c></row>'
            '<row r="4" hidden="1"><c r="A4"><v>100</v></c></row>'
            '<row r="5"><c r="A5"><f>SUBTOTAL(9,A1:A2)</f><v>6</v></c></row>')
    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}"><sheetData>{rows}</sheetData></worksheet>')
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1440 900
sleep 1
# Read the inline editor from the private X server. Edit the multiplier,
# then verify the reopened formula carries the required XLSX prefixes.
xdotool key --delay 170 ctrl+Home Right Down Down F2 ctrl+a ctrl+c
sleep 0.4
actual=$(timeout 3 xclip -selection clipboard -o)
echo "Editor: $actual"
test "$actual" = '=LET(qty,A1,qty*2)'
xdotool key --delay 170 End Left BackSpace 3 Return
sleep 0.5
# Delete must leave the follower untouched. Styling the anchor is safe.
xdotool key --delay 180 ctrl+Home Right Right Right Right Down Delete
sleep 0.4
xdotool key --delay 180 Up ctrl+b
sleep 0.4
xdotool key --delay 180 ctrl+Home 3 Return 5 Return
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
    assert row["B3"].findtext("{*}f") == "_xlfn.LET(_xlpm.qty,A1,_xlpm.qty*3)"
    assert row["B3"].findtext("{*}v") == "9"
    assert row["B1"].find("{*}f").get("ca") == "1"
    assert row["B1"].findtext("{*}v") == "1250.00"
    assert row["D1"].get("t") == "str"
    assert row["D1"].findtext("{*}v") == "=東京😀"
    assert row["C1"].findtext("{*}v") == "3750"
    assert row["E1"].find("{*}f").get("ref") == "E1:E2"
    assert row["E1"].findtext("{*}v") == "30"
    assert row["E2"].findtext("{*}v") == "50"
    assert row["H1"].findtext("{*}v") == "80"
    assert row["G1"].findtext("{*}v") == "10000"
    assert row["K1"].get("cm") == "1"
    assert row["E1"].get("cm") is None
    metadata = ET.fromstring(z.read("xl/metadata.xml"))
    assert metadata.find(".//{*}dynamicArrayProperties").get("fDynamic") == "1"
    assert row["K1"].find("{*}f").get("ref") == "K1:L1"
    assert row["K1"].find("{*}f").get("t") == "array"
    for ref, expected in (("K1", "5"), ("L1", "3")):
        assert row[ref].findtext("{*}v") == expected, ref
        assert cells[ref]["display"] == expected, ref
    for ref in ("I1", "J1"):
        assert row[ref].findtext("{*}f").startswith("_xlfn.AGGREGATE(")
        assert row[ref].findtext("{*}v") == "8", ref
        assert cells[ref]["display"] == "8", ref
assert cells["E1"]["style"]["bold"]
assert cells["E2"]["display"] == "50"
assert cells["H1"]["display"] == "80"
assert cells["F2"]["input"] == "=A2*$B$1"
assert cells["G1"]["display"] == "10000"
assert cells["B1"]["input"] == "=_xlfn.WXELEFUTURE(A1)"
assert cells["D1"]["display"] == "=東京😀"
assert cells["C1"]["display"] == "3750"
PY
# Reload on every iteration to catch obsolete cached followers blocking growth.
for quantity in 2 3; do
    kill "$app"
    wait "$app" || true
    "$1" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    sleep 1
    xdotool key --delay 180 ctrl+Home "$quantity" Return
    sleep .5
    xdotool key ctrl+s
    sleep 1.2
    python3 - "$book" "$quantity" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    root = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
    cells = {c.get("r"): c for c in root.findall(".//{*}c")}
    assert cells["A1"].findtext("{*}v") == sys.argv[2]
    assert cells["K1"].get("cm") == "1"
    ref = cells["K1"].find("{*}f").get("ref")
    assert cells["K1"].findtext("{*}v") == "5"
    if sys.argv[2] == "2":
        assert ref in ("K1", "K1:K1"), ref
        assert "L1" not in cells or cells["L1"].find("{*}v") is None
    else:
        assert ref == "K1:L1", ref
        assert cells["L1"].findtext("{*}v") == "3"
    rels = ET.fromstring(z.read("xl/_rels/workbook.xml.rels"))
    assert sum(r.get("Type", "").endswith("/sheetMetadata") for r in rels) == 1
    print("Saved dynamic range", ref)
PY
done
# Copy only L1, the second rank. Its input is empty but its numeric result is 3.
xdotool key --delay 110 ctrl+Home Right Right Right Right Right Right Right Right Right Right Right ctrl+c
sleep .5
xdotool key --delay 140 Right Right ctrl+v
sleep .5
xdotool key --delay 140 Down ctrl+shift+v
sleep .5
xdotool key ctrl+s
sleep 1.2
"$1" --inspect "$book" > "$scratch/partial.json"
python3 - "$scratch/partial.json" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1], encoding="utf8"))["content"]["Sheets"][0]["cells"]
for key in ("N1", "N2"):
    cell = cells.get(key, {})
    print(key, cell.get("input"), cell.get("value"))
    assert cell.get("input") == "3" and cell.get("value_type") == 1
assert "LARGE(" in cells["K1"]["input"]
PY
ISOLATED
