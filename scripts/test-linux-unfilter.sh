#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
binary=$1
book="$scratch/sales.xlsx"
python3 -B - "$book" "$2" <<'PY'
from pathlib import Path
from scripts import table_sales_fixture, saved_filter_fixture
import sys, zipfile
book = Path(sys.argv[1])
if sys.argv[2] == 'cut-price':
    saved_filter_fixture.create(book, False)
    sys.exit(0)
table = sys.argv[2].endswith('table')
source = Path('examples/売上集計.xlsx')
if table:
    source = book.with_name('table.xlsx')
    table_sales_fixture.create(source, 'append')
auto = b'<autoFilter ref="A1:D4"><filterColumn colId="1"><filters><filter val="3"/><filter val="2"/></filters></filterColumn></autoFilter>'
with zipfile.ZipFile(source) as src, zipfile.ZipFile(book, "x") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == 'xl/worksheets/wxele-sheet1.xml':
            data = data.replace(b'<row r="3" hidden="0"', b'<row r="3" hidden="1"')
            data = data.replace(b'SUM(D2:D4)', b'SUBTOTAL(109,D2:D4)').replace(b'<v>12600</v>', b'<v>8600</v>')
            if sys.argv[2].startswith('protected-'):
                protection = b'<sheetProtection sheet="1" autoFilter="0" password="0AB1"/>'
            else:
                protection = b''
            if not table:
                data = data.replace(b'</sheetData>', b'</sheetData>' + auto)
            data = data.replace(b'</sheetData>', b'</sheetData>' + protection)
        if name == 'xl/tables/table1.xml':
            data = data.replace(b'<autoFilter ref="A1:D4"/>', auto)
        dst.writestr(name, data)
PY
"$1" --open "$book" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
mode=$2
if [[ $mode == cut-price ]]; then
    xdotool key --delay 250 ctrl+Home Right Right Down ctrl+x
    sleep .5
    xdotool key --delay 250 Down ctrl+v
    sleep .6
    xdotool key ctrl+z sleep .6 key ctrl+y sleep .6
    save_changed_workbook "$book"
    python3 -B - "$book" <<'PY'
import sys
from scripts import saved_filter_fixture
saved_filter_fixture.verify(sys.argv[1], False, cut=True)
PY
    exit 0
fi
verify() {
    "$binary" --export-print "$book" "$scratch/current.pdf"
    python3 -B - "$book" "$mode" "$1" "$scratch" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read('xl/worksheets/wxele-sheet1.xml'))
    root = ET.fromstring(z.read('xl/tables/table1.xml')) if sys.argv[2].endswith('table') else sheet
    if sys.argv[2] == "cut-table":
        rules = {rule.get("sqref"): rule.find("{*}cfRule").get("type")
                 for rule in sheet.findall("{*}conditionalFormatting")}
        assert rules == {"D2:D4": "colorScale", "B2:B4 H2:H3": "duplicateValues"}, rules
        validations = {rule.get("sqref"): (rule.get("type"), rule.findtext("{*}formula1"),
                                           rule.findtext("{*}formula2"))
                       for rule in sheet.findall(".//{*}dataValidation")}
        assert validations["B2:B4 H2:H3"] == ("whole", "1", "10"), validations
        assert validations["C2:C4"] == ("list", '"100,150,800,1200,2500"', None), validations
        assert root.findtext(".//{*}calculatedColumnFormula") == "B2*C2"
        assert root.get("ref") == "A1:D5"
    if sys.argv[2].startswith('protected-'):
        protection = sheet.find('{*}sheetProtection')
        assert protection.get('sheet') == '1' and protection.get('autoFilter') == '0'
        assert protection.get('password') == '0AB1'
    auto = root.find('{*}autoFilter')
    assert auto.get('ref') == 'A1:D4'
    active = sys.argv[3] in ('filtered', 'moved')
    row = sheet.find(".//{*}row[@r='3']")
    total = sheet.find(".//{*}c[@r='D5']")
    print(sys.argv[2:], row.get('hidden'), total.findtext('{*}v'))
    assert (auto.find('.//{*}filters') is not None) == active
    assert (row.get('hidden') in ('1', 'true')) == active
    assert total.findtext('{*}f') == 'SUBTOTAL(109,D2:D4)'
    assert total.findtext('{*}v') == ('8600' if active else '12600')
from pathlib import Path
import runpy
folder = Path(sys.argv[4])
pages = runpy.run_path('scripts/compare-business-prints.py')['print_pages']
current = folder / 'current.pdf'
baseline = folder / (sys.argv[3] + '.pdf')
if baseline.exists():
    assert pages(current) == pages(baseline), 'Undo or redo changed printed content'
else:
    current.rename(baseline)
    if sys.argv[3] != 'filtered':
        assert pages(baseline) != pages(folder / 'filtered.pdf'), 'Edit did not change printed output'
PY
}
verify filtered
if [[ $mode == cut || $mode == cut-table ]]; then
    # The active filter hides row 3. Down must move from A2 to A4.
    xdotool key --delay 250 ctrl+Home Down ctrl+x
    sleep .5
    xdotool key --delay 250 Down ctrl+v
    for action in move undo redo; do
        stage=moved
        case "$action" in
            undo) xdotool key ctrl+z; stage=filtered ;;
            redo) xdotool key ctrl+y ;;
        esac
        sleep .6
        save_changed_workbook "$book"
        verify "$stage"
        "$binary" --inspect "$book" >"$scratch/model.json"
        python3 -B - "$scratch/model.json" "$stage" <<'PY'
import json, sys
from pathlib import Path
cells = json.loads(Path(sys.argv[1]).read_text())["content"]["Sheets"][0]["cells"]
actual = [cells.get(key, {}).get("input", "") for key in ("A2", "A3", "A4")]
expected = ["日本語 🦀", "中文 / 한국어", "Tiếng Việt"]
if sys.argv[2] == "moved":
    expected[0], expected[2] = "", expected[0]
assert actual == expected, actual
print(sys.argv[2], actual)
PY
    done
    exit 0
fi
xdotool key --delay 200 ctrl+Home alt+Down Home Return
sleep 0.6
save_changed_workbook "$book"
verify cleared
xdotool key ctrl+z
sleep 0.5
save_changed_workbook "$book"
verify filtered
xdotool key ctrl+y
sleep 0.5
save_changed_workbook "$book"
verify cleared
ISOLATED
