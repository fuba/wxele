#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
export SEARCH_MODE=${2:-exact}
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
python3 -B - "$scratch/names.xlsx" <<'PY'
import os, sys, zipfile
if os.environ["SEARCH_MODE"] == "protected":
    from scripts import protected_sheet
    protected_sheet.create(sys.argv[1] + ".original")
    with zipfile.ZipFile(sys.argv[1] + ".original") as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/worksheets/wxele-sheet1.xml":
                data = data.replace(b'<c r="D1" s="3"/>', b'<c r="D1" s="3"><v>10</v></c>')
            dst.writestr(name, data)
    sys.exit(0)
sheet = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Tokyo</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Tokyo2</t></is></c></row>
<row r="3"><c r="A3" t="str"><f>"Tokyo"</f><v>Tokyo</v></c></row>
<row r="4"><c r="A4" t="str"><f>"Tokyo2"</f><v>Tokyo2</v></c></row>
</sheetData></worksheet>"""
if os.environ["SEARCH_MODE"] == "multi":
    for r in (1, 2):
        extras = "".join(f'<c r="{col}{r}" t="inlineStr"><is><t>Tokyo</t></is></c>' for col in "BC")
        sheet = sheet.replace(f'<row r="{r}">', f'<row r="{r}">{extras}')
other = sheet.replace("Tokyo2","Tokyo3").replace("Tokyo","Osaka")
for row in (5, 6):
    extra = f'<row r="{row}"><c r="A{row}" t="inlineStr"><is><t>Osaka</t></is></c></row>'
    other = other.replace("</sheetData>", extra + "</sheetData>")
if os.environ["SEARCH_MODE"] in ("visible", "wildcard"):
    other = other.replace('<sheetData>', '<cols><col min="2" max="2" hidden="1"/></cols><sheetData>')
    other = other.replace('</sheetData>', """
    <row r="7" hidden="1"><c r="A7" t="inlineStr"><is><t>Osaka</t></is></c></row>
    <row r="8" hidden="1"><c r="A8" t="inlineStr"><is><t>Tokyo</t></is></c></row>
    <row r="9"><c r="B9" t="inlineStr"><is><t>Tokyo</t></is></c></row>
    </sheetData>""")
if os.environ["SEARCH_MODE"] in ("merged", "visible"):
    # The first workbook replacement must leave C1 intact. The reverse
    # search should wrap to A6, never to E10 under the second merged field.
    sheet = sheet.replace('</row>', '<c r="C1" t="inlineStr"><is><t>Tokyo</t></is></c></row>', 1)
    sheet = sheet.replace('</sheetData>', '</sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells>')
    other = other.replace('</sheetData>', """
    <row r="10"><c r="D10" t="inlineStr"><is><t>Notes</t></is></c>
    <c r="E10" t="inlineStr"><is><t>Osaka</t></is></c></row>
    </sheetData><mergeCells count="1"><mergeCell ref="D10:E10"/></mergeCells>""")
if os.environ["SEARCH_MODE"] == "wildcard":
    sheet = sheet.replace("<t>Tokyo", "<t>T👩‍💻kyo")
    other = other.replace("<t>Osaka</t>", "<t>O🇯🇵aka</t>")
if os.environ["SEARCH_MODE"] == "width":
    sheet = sheet.replace("<t>Tokyo", "<t>Ｔｏｋｙｏ")
    other = other.replace("<t>Osaka", "<t>Ｏｓａｋａ")
if os.environ["SEARCH_MODE"] == "cross":
    sheet = sheet.replace("Tokyo", "1👩‍💻3")
    other = other.replace("Osaka", "1東京3")
    other = other.replace("<sheetData>", '<cols><col min="2" max="2" hidden="1"/></cols><sheetData>')
    other = other.replace("</sheetData>", """
    <row r="7" hidden="1"><c r="A7" t="inlineStr"><is><t>1大阪3</t></is></c></row>
    <row r="8"><c r="B8" t="inlineStr"><is><t>1大阪3</t></is></c></row>
    </sheetData>""")
with zipfile.ZipFile("examples/売上月報.xlsx") as source, zipfile.ZipFile(sys.argv[1],"w") as dest:
    for name in source.namelist():
        parts = {"xl/worksheets/wxele-sheet1.xml": sheet, "xl/worksheets/wxele-sheet2.xml": other}
        dest.writestr(name, parts[name] if name in parts else source.read(name))
PY
if [[ $SEARCH_MODE == cross ]]; then
    mkdir "$WXELE_SEARCH_OUTPUT"
    cp "$scratch/names.xlsx" "$WXELE_SEARCH_OUTPUT/source.xlsx"
fi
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
    click "$1" "${3:-67}"
    xdotool key ctrl+a
    xdotool type --delay 80 "$2"
    sleep 0.3
}
if [[ $SEARCH_MODE == multi ]]; then
    field 95 Tokyo 55
    field 340 Kyoto 55
    xdotool mousemove --window "$window" 77 203 sleep .3 mousedown 1 sleep .3
    xdotool mousemove --window "$window" 77 223 sleep .3 mouseup 1 sleep .4
    xdotool keydown ctrl sleep .3 mousemove --window "$window" 201 203 sleep .3 mousedown 1 sleep .3
    xdotool mousemove --window "$window" 201 223 sleep .3 mouseup 1 sleep .4 keyup ctrl
    xdotool key F3 sleep .5 key shift+F3 sleep .5
    click 485 67
    save_changed_workbook "$scratch/names.xlsx"
    "$binary" --inspect "$scratch/names.xlsx" >"$scratch/changed"
    xdotool key ctrl+z sleep .5
    save_changed_workbook "$scratch/names.xlsx"
    "$binary" --inspect "$scratch/names.xlsx" >"$scratch/restored"
    python3 - "$scratch" <<'PY'
import json, sys
for stage, city in (("changed", "Kyoto"), ("restored", "Tokyo")):
    cells = json.load(open(sys.argv[1] + "/" + stage))["content"]["Sheets"][0]["cells"]
    values = {key: cell["input"] for key, cell in cells.items()}
    for key in ("A1", "C1", "C2"):
        assert values[key] == city, values
    assert values["A2"] == city + "2" and values["B1"] == values["B2"] == "Tokyo", values
    assert values["A3"] == '="Tokyo"' and values["A4"] == '="Tokyo2"', values
    print(stage, values)
PY
    exit 0
fi
if [[ $SEARCH_MODE == protected ]]; then
    # "10" appears in a locked, hidden expression and an unlocked input.
    field 95 10 55
    field 340 20 55
    click 570 67
    save_changed_workbook "$scratch/names.xlsx"
    "$binary" --inspect "$scratch/names.xlsx" >"$scratch/names.json"
    python3 - "$scratch/names.json" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
assert cells["B1"]["style"]["formula_hidden"]
assert cells["B1"]["input"] == "=A1*10" and cells["B1"]["value"] == "30"
assert cells["D1"]["input"] == "20"
print("Protected expression retained, unlocked input replaced.")
PY
    exit 0
fi
if [[ $SEARCH_MODE == cross ]]; then
    click 713 67
    click 795 56
    click 795 80
    click 290 84
    field 95 '1*3' 55
    field 340 7 55
    click 660 67
    save_changed_workbook "$scratch/names.xlsx"
    cp "$scratch/names.xlsx" "$WXELE_SEARCH_OUTPUT/linux.xlsx"
    exit 0
fi
if [[ $SEARCH_MODE == width ]]; then click 921 56; fi
if [[ $SEARCH_MODE == visible || $SEARCH_MODE == wildcard ]]; then click 290 84; fi
tokyo=Tokyo
osaka=Osaka
if [[ $SEARCH_MODE == wildcard ]]; then
    click 795 80
    tokyo='T?k*o'
    osaka='O?*a'
fi
if [[ $SEARCH_MODE == case ]]; then
    click 921 80
    tokyo=tOKyo
    osaka=oSAka
fi
field 95 "$tokyo" 55
field 340 Kyoto 55
click 713 67
click 795 56
click 660 67
# Partial replacement now touches only A2. A3 and A4 contain formulas.
click 713 67
field 340 Osaka 55
click 570 67
# A2 now contains Osaka2. Exact workbook search must jump to Osaka on sheet two.
click 713 67
click 45 84
field 95 "$osaka" 55
# From A1, reverse wraps to A6. Moving forward by mistake would reach A5.
xdotool key F3
sleep 0.45
xdotool key shift+F3
sleep 0.45
field 340 Nara 55
click 485 67
xdotool key F3
sleep 0.45
field 340 Kobe 55
click 485 67
save_changed_workbook "$scratch/names.xlsx"
"$binary" --inspect "$scratch/names.xlsx" >"$scratch/names.json"
python3 - "$scratch/names.json" <<'PY'
import json,sys,os
sheets=json.load(open(sys.argv[1],encoding="utf8"))["content"]["Sheets"]
cells=sheets[0]["cells"]
actual=[cells[f"A{i}"]["input"] for i in range(1,5)]
print(actual)
assert actual==["Kyoto","Osaka2",'="Tokyo"','="Tokyo2"']
other=[sheets[1]["cells"][f"A{i}"]["input"] for i in range(1,5)]
print(other)
expected = {"width": "Ｏｓａｋａ", "wildcard": "O🇯🇵aka"}.get(os.environ["SEARCH_MODE"], "Osaka")
if os.environ["SEARCH_MODE"] in ("merged", "visible"):
    assert sheets[0]["merges"] == ["A1:C1"] and sheets[1]["merges"] == ["D10:E10"]
    assert cells["C1"]["input"] == "Tokyo", cells["C1"]["input"]
    assert sheets[1]["cells"]["E10"]["input"] == "Osaka"
assert sheets[1]["cells"]["A5"]["input"] == expected
assert sheets[1]["cells"]["A6"]["input"]=="Nara"
if os.environ["SEARCH_MODE"] in ("visible", "wildcard"):
    assert [sheets[1]["cells"][ref]["input"] for ref in ("A7","A8","B9")] == [expected,"Tokyo","Tokyo"]
assert other==["Kobe","Ｏｓａｋａ3" if os.environ["SEARCH_MODE"]=="width" else "Osaka3",'="Osaka"','="Osaka3"']
PY
ISOLATED
