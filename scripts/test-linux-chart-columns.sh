#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
# Optional second argument: a new directory for cross-platform replay.
replay=${2:-}
if [[ -n $replay ]]; then mkdir -- "$replay"; fi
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
    z.writestr('xl/workbook.xml', f'''<workbook xmlns="{s}" xmlns:r="{r}">
        <sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets>
</workbook>''')
    z.writestr('xl/worksheets/sheet1.xml', f'''<worksheet xmlns="{s}"><sheetData>
        <row r="1"><c r="A1" t="inlineStr"><is><t>東京</t></is></c><c r="B1"><v>999</v></c><c r="C1"><v>12</v></c><c r="D1"><v>14</v></c></row>
        <row r="2"><c r="A2" t="inlineStr"><is><t>台北</t></is></c><c r="C2"><v>21</v></c><c r="D2"><v>23</v></c></row>
        <row r="3"><c r="A3" t="inlineStr"><is><t>서울</t></is></c><c r="C3"><v>31</v></c><c r="D3"><v>33</v></c></row>
        </sheetData></worksheet>''')
PY
"$1" --open "$book" --ribbon 挿入 &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1400 850
sleep 1
drag() {
    xdotool mousemove --window "$window" "$1" 230 sleep .3 mousedown 1 sleep .3 \
        mousemove --window "$window" "$2" 270 sleep .4 mouseup 1 sleep .3
}
drag 205 267
xdotool keydown ctrl sleep .3
drag 76 76
xdotool keyup ctrl sleep .3
click() {
    xdotool mousemove --window "$window" "$1" "$2" sleep .3 click 1 sleep .5
}
# Use selected areas, then insert the default column chart.
click 940 56
click 1010 66
xdotool sleep .6 key ctrl+s sleep 1
"$1" --export-print "$book" "$scratch/chart.pdf"
python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    part, = [name for name in book.namelist() if name.startswith("xl/charts/") and name.endswith(".xml")]
    chart = ET.fromstring(book.read(part))
    series = chart.findall(".//{*}ser")
    assert len(series) == 2, len(series)
    for item, col, values in zip(series, "CD", [["12", "21", "31"], ["14", "23", "33"]]):
        for tag, letter, expected in (("cat", "A", ["東京", "台北", "서울"]), ("val", col, values)):
            source = item.find("{*}" + tag)
            formula = source.find(".//{*}f").text
            assert formula == f"'帳票'!${letter}$1:${letter}$3", formula
            cached = [v.text for v in source.findall(".//{*}pt/{*}v")]
            assert cached == expected, cached
import runpy, pathlib
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
ops = commands(pathlib.Path(sys.argv[1]).with_name("chart.pdf"))
text = "".join(v for v in ops if isinstance(v, str))
assert "東京台北서울系列1系列2グラフ" in text and "系列3" not in text, text
print("Ctrl-drag C:D then A, insert, save, reopen and print two chart series passed")
PY
if [[ -n $replay ]]; then cp "$book" "$scratch/chart.pdf" "$replay/"; fi
ISOLATED
