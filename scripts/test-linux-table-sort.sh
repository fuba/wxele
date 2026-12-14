#!/usr/bin/env bash
# A defined XLSX table must not absorb the adjoining column or its own totals.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/sales.xlsx"
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
python3 - "$book" "${2:-sort}" <<'PY'
import sys, zipfile
rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
    for name in src.namelist():
        xml = src.read(name).decode()
        if name == "xl/workbook.xml":
            xml = xml.replace("</sheets>", """</sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">'売上集計'!$A$1:$D$5</definedName></definedNames>""")
        if name == "xl/worksheets/wxele-sheet1.xml":
            if sys.argv[2] == "unique":
                xml = xml.replace('<c r="B3" s="2"><v>5</v>', '<c r="B3" s="2"><v>3</v>')
            xml = xml.replace("合計", "販売実績").replace('ref="A1:D5"', 'ref="A1:E5"')
            xml = xml.replace('</row><row r="4"', '<c r="E3"><v>999</v></c></row><row r="4"')
            xml = xml.replace("</worksheet>", f'<drawing xmlns:r="{rel}" r:id="rIdDrawing"/><tableParts xmlns:r="{rel}" count="1"><tablePart r:id="rIdTable"/></tableParts></worksheet>')
        if name == "[Content_Types].xml":
            xml = xml.replace("</Types>", '<Override PartName="/xl/charts/wxele-chart0-0.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/><Override PartName="/xl/drawings/wxele-drawing0.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/></Types>')
            xml = xml.replace("</Types>", '<Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/></Types>')
        dst.writestr(name, xml)
    dst.writestr("xl/worksheets/_rels/wxele-sheet1.xml.rels", f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdDrawing" Type="{rel}/drawing" Target="../drawings/wxele-drawing0.xml"/><Relationship Id="rIdTable" Type="{rel}/table" Target="../tables/table1.xml"/></Relationships>')
    with zipfile.ZipFile("examples/凡例上-棒.xlsx") as charts:
        for part in charts.namelist():
            if part.startswith("xl/drawings/"):
                dst.writestr(part, charts.read(part))
            if part.startswith("xl/charts/"):
                xml = charts.read(part).decode().replace("複数系列", "売上集計")
                dst.writestr(part, xml.replace("$5</c:f>", "$4</c:f>"))
    columns = "".join(f'<tableColumn id="{i}" name="{label}"/>' for i, label in enumerate(["商品","数量","単価","金額"], 1))
    if sys.argv[2] in ("append", "paste"):
        columns = columns.replace('name="金額"/>', 'name="金額"><calculatedColumnFormula>B2*C2</calculatedColumnFormula></tableColumn>')
    dst.writestr("xl/tables/table1.xml", f'<table xmlns="{ns}" id="1" name="Sales" displayName="Sales" ref="A1:D5" totalsRowCount="1"><autoFilter ref="A1:D4"/><tableColumns count="4">{columns}</tableColumns></table>')
PY
"$1" --open "$book" --ribbon データ &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 850
sleep 1
# Explicitly enabling headers must not skip the first record a second time.
if [[ ${2:-} == header ]]; then
    xdotool mousemove --window "$window" 357 71 sleep .3 click 1 sleep .5
fi
# Click a unit price, then Ascending.
xdotool mousemove --window "$window" 393 225 sleep .3 click 1 sleep .6
if [[ ${2:-} == paste ]]; then
    xdotool key --delay 150 ctrl+Home Down Down Down Down
    printf '東京\t4\t100\nViệt 🦀\t6\t150' | xclip -selection clipboard -in
    sleep .4
    xdotool key ctrl+v sleep .9 key ctrl+z sleep .6 key ctrl+y sleep .6
elif [[ ${2:-} == append ]]; then
    # Enter the last price, then Tab across the formula column to a new record.
    xdotool key --delay 160 ctrl+Home Down Down Down Right Right
    xdotool type --delay 100 2500
    xdotool key --delay 350 Tab Tab
    sleep .6
    xdotool type --delay 100 Sales
    xdotool key Tab sleep .4 key 4 sleep .3 key Tab sleep .4
    xdotool type --delay 90 100
    xdotool key Return sleep .6
elif [[ ${2:-} == unique ]]; then
    xdotool mousemove --window "$window" 393 49 click 1 sleep .3 key b sleep .4
    xdotool mousemove --window "$window" 683 60 sleep .3 click 1 sleep .7
    xdotool key ctrl+z sleep .6 key ctrl+y sleep .6
else
    xdotool mousemove --window "$window" 273 63 sleep .3 click 1 sleep .7
fi
save_changed_workbook "$book"
"$1" --export-print "$book" "$scratch/sales.pdf" | grep '^1 pages,'
"$1" --export-print "$book" "$scratch/chart.pdf" --chart 1 | grep '^1 pages,'
python3 - "$scratch/sales.pdf" "${2:-sort}" <<'PY'
import pathlib, runpy, sys
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
text = ''.join(s for s in commands(pathlib.Path(sys.argv[1])) if isinstance(s, str))
total = {"paste": "13900", "append": "13000", "unique": "8600"}.get(sys.argv[2], "12600")
chart = ''.join(s for s in commands(pathlib.Path(sys.argv[1]).with_name("chart.pdf")) if isinstance(s, str))
print("Printed chart:", chart)
assert "販売実績" not in chart and "日本語" in chart and "Tiếng Việt" in chart
assert ("中文" in chart) == (sys.argv[2] != "unique")
if sys.argv[2] == "paste":
    assert "東京" in chart and "Việt 🦀" in chart
elif sys.argv[2] == "append":
    assert "Sales" in chart
print("Printed cells:", text)
assert text.count("販売実績") == 1 and total in text.replace(",", "") and "999" not in text
PY
python3 - "$book" "${2:-sort}" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml"))
    table = ET.fromstring(book.read("xl/tables/table1.xml"))
    unique = sys.argv[2] == "unique"
    append = sys.argv[2] == "append"
    paste = sys.argv[2] == "paste"
    end = 7 if paste else 6 if append else 4 if unique else 5
    chart = ET.fromstring(book.read("xl/charts/wxele-chart0-0.xml"))
    series = chart.findall(".//{*}ser")
    assert len(series) == 3
    for item, column in zip(series, "BCD"):
        for field, letter in [("cat", "A"), ("val", column)]:
            source = item.find("{*}" + field)
            ref = source.findtext(".//{*}f")
            assert ref.endswith(f"!${letter}$2:${letter}${end-1}"), ref
            assert int(source.find(".//{*}ptCount").get("val")) == end-2
    amounts = [float(pt.findtext("{*}v")) for pt in series[2].find("{*}val").findall(".//{*}pt")]
    print("Chart amounts", amounts)
    assert sum(amounts) == (13900 if paste else 13000 if append else 8600 if unique else 12600)
    workbook = ET.fromstring(book.read("xl/workbook.xml"))
    area = workbook.find(".//{*}definedName[@name='_xlnm.Print_Area']").text
    assert area.endswith(f"!$A$1:$D${end}"), area
    assert table.get("ref") == f"A1:D{end}", table.attrib
    assert table.find("{*}autoFilter").get("ref") == f"A1:D{end-1}"
    assert table.get("totalsRowCount") == "1"
    shared = list(ET.fromstring(book.read("xl/sharedStrings.xml"))) if "xl/sharedStrings.xml" in book.namelist() else []
cells = {cell.get("r"): cell for cell in sheet.findall(".//{*}c")}
def value(address):
    cell = cells[address]
    if cell.get("t") == "s":
        cell = shared[int(cell.findtext("{*}v"))]
    return cell.findtext(".//{*}t") or cell.findtext("{*}v")
if paste:
    assert [value(f"{col}5") for col in "ABCD"] == ["東京", "4", "100", "400"]
    assert [value(f"{col}6") for col in "ABCD"] == ["Việt 🦀", "6", "150", "900"]
    assert value("A7") == "販売実績" and value("B7") == "20" and value("D7") == "13900"
    for row in (5,6):
        assert cells[f"D{row}"].findtext("{*}f") == f"B{row}*C{row}"
    for col in "BD":
        assert cells[col+"7"].findtext("{*}f") == f"SUM({col}2:{col}6)"
    print("Verified two pasted records, calculated amounts and moved totals after undo/redo")
    sys.exit()
if append:
    assert [value(f"{col}5") for col in "ABCD"] == ["Sales", "4", "100", "400"]
    assert value("A6") == "販売実績" and value("B6") == "14" and value("D6") == "13000"
    assert cells["D5"].findtext("{*}f") == "B5*C5"
    for col in "BD":
        assert cells[col+"6"].findtext("{*}f") == f"SUM({col}2:{col}5)"
    print("Verified Tab append, calculated column, filter and totals")
    sys.exit()
if unique:
    assert [value(f"A{row}") for row in range(1,5)] == ["商品", "日本語 🦀", "Tiếng Việt", "販売実績"]
    assert value("E3") == "999" and value("D4") == "8600" and value("B4") == "5"
    assert cells["D3"].findtext("{*}f") == "B3*C3"
    for col in "BD":
        assert cells[col+"4"].findtext("{*}f") == f"SUM({col}2:{col}3)"
        assert col+"5" not in cells
    print("Verified smaller table, filter, moved formulas and totals after undo/redo")
    sys.exit()
labels = [value(f"A{row}") for row in range(1,6)]
print(labels)
assert labels == ["商品", "中文 / 한국어", "日本語 🦀", "Tiếng Việt", "販売実績"]
assert value("E3") == "999" and value("D5") == "12600"
for row in range(2,5):
    assert cells[f"D{row}"].findtext("{*}f") == f"B{row}*C{row}"
PY
ISOLATED
