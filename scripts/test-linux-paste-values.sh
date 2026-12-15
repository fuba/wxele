#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.xlsx"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
launch() {
    "$binary" --open "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 "${height:-940}"
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
if [[ ${2:-} == protected ]]; then
    book="$scratch/protected.xlsx"
    python3 - "$book" <<'PY'
import sys, zipfile
with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/styles.xml":
            data = data.replace(b'<cellXfs count="3">', b'<cellXfs count="5">').replace(
                b'</cellXfs>', b'<xf xfId="0" applyProtection="1"><protection locked="0"/></xf>'
                b'<xf xfId="0" applyProtection="1"><protection hidden="1"/></xf></cellXfs>')
        elif name == "xl/worksheets/wxele-sheet1.xml":
            data = (b'<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                    b'<sheetViews><sheetView workbookViewId="0" showFormulas="1"/></sheetViews>'
                    b'<sheetData><row r="1"><c r="A1" s="3"><v>3</v></c>'
                    b'<c r="B1" s="4"><f>A1*10</f><v>30</v></c>'
                    b'<c r="C1"><f>A1+5</f><v>8</v></c><c r="D1" s="3"/></row>'
                    b'<row r="2"><c r="E2" s="3"/></row></sheetData>'
                    b'<sheetProtection sheet="1" objects="1" password="0AB1"/></worksheet>')
        dst.writestr(name, data)
PY
    launch "$book"
    # Copy the hidden formula while it evaluates to 30, then change its precedent.
    keys ctrl+Home Right ctrl+c
    keys Right Right ctrl+v
    # A1 -> D1 -> E2 and back. B1 and C1 are locked formulas.
    keys Escape ctrl+Home 6 Tab Tab 8 shift+Tab shift+Tab 7 Return
    keys ctrl+Home Right 9 Return Escape
    keys ctrl+Home shift+Right Delete Escape
    printf '8\t99' | xclip -selection clipboard -in
    sleep .4
    keys ctrl+Home ctrl+v
    keys Escape ctrl+s
    sleep 1
    "$binary" --inspect "$book" >"$scratch/book.json"
    "$binary" --export-print "$book" "$scratch/book.pdf"
    python3 - "$scratch/book.json" "$book" "$scratch/book.pdf" <<'PY'
import json, sys, zipfile, xml.etree.ElementTree as ET
with open(sys.argv[1], encoding="utf-8") as f:
    cells = json.load(f)["content"]["Sheets"][0]["cells"]
assert cells["A1"]["input"] == "7" and cells["A1"]["style"]["unlocked"]
assert cells["B1"]["input"] == "=A1*10" and cells["B1"]["value"] == "70"
assert cells["B1"]["style"]["formula_hidden"]
assert cells["E2"]["input"] == "8", cells.get("E2")
assert cells["D1"]["input"] == "30" and cells["D1"]["style"]["unlocked"], cells.get("D1")
import runpy
from pathlib import Path
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[3]))
printed = "".join(op for page in pages for op in page if isinstance(op, str))
assert "70" in printed and "A1*10" not in printed and "=A1+5" in printed, printed
print("Protected print:", printed)
with zipfile.ZipFile(sys.argv[2]) as z:
    protection = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml")).find("{*}sheetProtection")
    assert protection.get("sheet") == "1" and protection.get("password") == "0AB1"
print("Protected input saved, locked formula recalculated and mixed paste rejected")
PY
    exit 0
fi
if [[ ${2:-} == date-system ]]; then
    python3 - "$scratch/source.xlsx" <<'PY'
import sys, zipfile
with zipfile.ZipFile('examples/売上集計.xlsx') as src, zipfile.ZipFile(sys.argv[1], 'w') as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == 'xl/workbook.xml':
            data = data.replace(b'<sheets>', b'<workbookPr date1904="1"/><sheets>')
        elif name == 'xl/styles.xml':
            data = data.replace(b'<cellXfs count="3">', b'<cellXfs count="4">').replace(
                b'</cellXfs>', b'<xf numFmtId="22" applyNumberFormat="1" xfId="0"/></cellXfs>')
        elif name == 'xl/worksheets/wxele-sheet1.xml':
            data = (b'<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                    b'<sheetData><row r="1"><c r="A1" s="3"><v>44000.5</v></c>'
                    b'<c r="B1" s="3"><f>A1+1</f><v>44001.5</v></c></row></sheetData></worksheet>')
        dst.writestr(name, data)
PY
    launch "$scratch/source.xlsx"
    keys ctrl+Home shift+Right ctrl+c
    keys ctrl+n
    keys ctrl+v
    keys ctrl+Home Down ctrl+shift+v
    keys ctrl+s
    book="$scratch/book.xlsx"
    for attempt in {1..60}; do
        [[ -s $book ]] && break
        sleep .15
    done
    python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read('xl/worksheets/wxele-sheet1.xml'))
cells = {c.get('r'): c for c in sheet.iterfind('.//{*}c')}
for addr, expected in [('A1', 45462.5), ('A2', 45462.5), ('B2', 45463.5)]:
    value = cells[addr].findtext('{*}v')
    print(addr, value)
    assert float(value) == expected
assert cells['B1'].findtext('{*}f') == 'A1+1'
assert cells['B2'].find('{*}f') is None
PY
    exit 0
fi
if [[ ${2:-} == saved-filter ]]; then
    source scripts/linux-save-check.sh
    book="$scratch/filtered.xlsx"
    python3 -B scripts/saved_filter_fixture.py create "$book" saved-filter
    launch "$book"
    prices() {
        printf '%s' "$1" | xclip -selection clipboard -i
        sleep 0.35
        keys ctrl+Home Right Right Down "$2"
        sleep 0.5
    }
    verify() {
        save_changed_workbook "$book"
        python3 - "$book" "$@" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read('xl/worksheets/wxele-sheet1.xml'))
cells = {c.get('r'): c.findtext('{*}v') for c in sheet.findall('.//{*}c')}
actual = [cells.get(key) for key in ('C2','C3','C4','C5','D5')]
print('Prices, blank total cell, grand total:', actual)
assert actual == [sys.argv[2] or None, '800', sys.argv[3] or None, None, sys.argv[4]]
assert sheet.find(".//{*}row[@r='3']").get('hidden') == '1'
assert sheet.find('{*}autoFilter').get('ref') == 'A1:D4'
PY
    }
    prices $'100\n200' ctrl+v
    verify 100 200 4700
    prices $'500\n600' ctrl+shift+v
    verify 500 600 6700
    keys ctrl+z
    verify 100 200 4700
    # A rejected overflow must not consume an undo step or touch C5.
    prices $'1\n2\n3\n4' ctrl+v
    keys ctrl+z
    verify 1200 2500 12600
    # Select C2:C4 across the excluded row. Clearing twice is one undo step.
    keys ctrl+Home Right Right Down shift+Down Delete Delete
    verify '' '' 4000
    keys ctrl+z
    verify 1200 2500 12600
    keys ctrl+Home Right Right Down shift+Down ctrl+d
    verify 1200 1200 10000
    keys ctrl+z
    verify 1200 2500 12600
    exit 0
fi
printf '商品,数量,単価,売上\n鉛筆,3,120,\n定規,2,250,\n' >"$scratch/source.csv"
if [[ ${2:-} == menu-* ]]; then
    height=800
    printf '商品,数量,単価,売上,備考\n鉛筆,3,120,,77\n定規,2,250,99,\n' >"$scratch/source.csv"
fi
if [[ ${2:-} == menu-nonblank* ]]; then
    printf '商品,数量,単価,売上,備考,残数\n鉛筆,3,120,,,0\n定規,2,250,99,保持,8\n' >"$scratch/source.csv"
fi
launch "$scratch/source.csv"
keys ctrl+Home Down Right Right Right
xdotool type --delay 180 "=B2*C2"
keys Return
keys ctrl+b
if [[ ${2:-} == menu-insert-rows ]]; then
    keys ctrl+Home Down shift+Right shift+Right shift+Right ctrl+c
    keys ctrl+Home Down Down
elif [[ ${2:-} == menu-nonblank-text ]]; then
    printf '360\t\t0' | xclip -selection clipboard -in
    sleep .4
elif [[ ${2:-} == menu-nonblank ]]; then
    keys Up shift+Right shift+Right ctrl+c
    keys ctrl+Home Down Down Right Right Right
elif [[ ${2:-} == menu-transpose* || ${2:-} == menu-insert-columns ]]; then
    keys Up shift+Right ctrl+c
    keys ctrl+Home Down Down Right Right Right
else
    keys Up ctrl+c
    keys Down
fi
if [[ ${2:-} == formulas || ${2:-} == menu-* ]]; then
    case "$2" in
        formulas) xdotool mousemove --window "$window" 148 110 sleep .25 click 1 ;;
        menu-*)
            anchor=340
            case "$2" in
                menu-insert-rows) item=8; anchor=80 ;;
                menu-insert-columns) item=9 ;;
                menu-styles) item=4 ;;
                menu-values) item=5 ;;
                menu-nonblank) item=10 ;;
                menu-nonblank-text) item=5 ;;
                menu-transpose-values) item=11 ;;
                menu-transpose) item=6 ;;
                menu-formulas) item=7 ;;
                *) exit 2 ;;
            esac
            xdotool mousemove --window "$window" "$anchor" 224 sleep .2 click 3
            sleep .4
            xdotool mousemove --window "$window" "$((anchor + 55))" "$((224 + 4 + 34 * item + 17))" sleep .2 click 1
            ;;
    esac
    sleep .6
    keys ctrl+z
    keys ctrl+y
    keys ctrl+s
    book="$scratch/book.xlsx"
    for attempt in {1..60}; do
        [[ -s $book ]] && break
        sleep .15
    done
    "$binary" --inspect "$book" >"$scratch/book.json"
    python3 - "$scratch/book.json" "$2" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    cells = json.load(f)["content"]["Sheets"][0]["cells"]
source = "F2" if sys.argv[2] == "menu-insert-columns" else "D2"
assert cells[source]["input"] == "=B2*C2" and not cells[source]["style"]["bold"]
if sys.argv[2] == "menu-insert-rows":
    assert cells["A3"]["value"] == "鉛筆" and cells["A4"]["value"] == "定規"
    assert cells["D4"]["input"] == "99" and cells["D4"]["style"]["bold"]
if sys.argv[2] == "menu-insert-columns":
    assert cells["E3"]["input"] == "77" and cells["G2"]["input"] == "77"
    assert cells["F3"]["input"] == "99" and cells["F3"]["style"]["bold"]
expected = {
    'menu-insert-rows': ('=B3*C3', '360', False),
    'menu-insert-columns': ('=B3*C3', '500', False),
    'menu-styles': ('99', '99', False),
    'menu-values': ('360', '360', True),
    'menu-nonblank': ('360', '360', True),
    'menu-nonblank-text': ('360', '360', True),
    'menu-transpose-values': ('360', '360', True),
    'menu-transpose': ('=B3*C3', '500', False),
}.get(sys.argv[2], ('=B3*C3', '500', True))
if sys.argv[2].startswith('menu-nonblank'):
    assert cells["E3"]["value"] == "保持", cells["E3"]
    assert cells["F3"]["input"] == "0", cells["F3"]
if sys.argv[2].startswith('menu-transpose'):
    assert cells["D4"]["input"] == "77"
cell = cells["D3"]
actual = (cell["input"], cell["value"], cell["style"]["bold"])
print(sys.argv[2], actual)
assert actual == expected, expected
PY
    exit 0
fi
keys ctrl+shift+v
sleep 1
# Replace a still-active internal copy with tab-separated external values.
if [[ ${2:-} == keyboard ]]; then
    keys ctrl+Home Down Down Down
else
    xdotool mousemove --window "$window" 80 308
    sleep 0.3
    xdotool click 1
    sleep 0.6
fi
keys ctrl+i
printf '00123\t=2+3\t-15.25\t東京\n00045\t=1+1\t1200\t大阪' | xclip -selection clipboard -i
sleep 0.35
keys ctrl+shift+v
sleep 2
keys ctrl+z
keys ctrl+y
keys ctrl+s
book="$scratch/book.xlsx"
for attempt in {1..60}; do
    [[ -s $book ]] && break
    sleep 0.15
done
"$binary" --inspect "$book" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    cells = json.load(f)["content"]["Sheets"][0]["cells"]
for key, cell in cells.items():
    print(key, cell["input"], cell["value"], cell["value_type"])
assert cells["D2"]["input"] == "=B2*C2"
assert cells["D3"]["input"] == "360" and cells["D3"]["style"]["bold"]
assert cells["A4"]["style"]["italic"]
for key, value in {"A4":"00123", "A5":"00045", "B4":"=2+3", "B5":"=1+1", "D4":"東京", "D5":"大阪"}.items():
    assert cells[key]["value_type"] == 2 and cells[key]["value"] == value
for key, value in {"C4":"-15.25", "C5":"1200"}.items():
    assert cells[key]["value_type"] == 1 and cells[key]["value"] == value
PY
ISOLATED
