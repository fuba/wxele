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
printf '商品,数量,金額\n鉛筆,2,300\n手帳,3,750\n' >"$scratch/input.csv"
book="$scratch/input.csv"
if [[ ${2:-} == saved-filter || ${2:-} == filtered-tail ]]; then
    book="$scratch/filtered.xlsx"
    python3 - "$book" "$2" <<'PY'
import sys, zipfile
with zipfile.ZipFile('examples/売上集計.xlsx') as src, zipfile.ZipFile(sys.argv[1], 'w') as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == 'xl/worksheets/wxele-sheet1.xml':
            row, other = (4, 5) if sys.argv[2] == 'filtered-tail' else (3, 2)
            data = data.replace(f'<row r="{row}" hidden="0"'.encode(),
                                f'<row r="{row}" hidden="1"'.encode())
            data = data.replace(b'</sheetData>', b'</sheetData><autoFilter ref="A1:D4">'
                b'<filterColumn colId="1"><filters><filter val="3"/><filter val="%d"/>'
                b'</filters></filterColumn></autoFilter>' % other)
        dst.writestr(name, data)
PY
fi
"$binary" --open "$book" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
if [[ ${2:-} == saved-filter || ${2:-} == filtered-tail ]]; then
    source scripts/linux-save-check.sh
    # Select just the two visible prices. C5 must receive the total in both cases.
    xdotool key --delay 180 ctrl+Home Right Right Down shift+Down
    sleep 0.5
    xdotool key --delay 150 alt+equal
    sleep 0.5
    save_changed_workbook "$book"
    python3 - "$book" "$2" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read('xl/worksheets/wxele-sheet1.xml'))
assert sheet.find('{*}autoFilter').get('ref') == 'A1:D4'
row, total = (4, '2000') if sys.argv[2] == 'filtered-tail' else (3, '3700')
assert sheet.find(f".//{{*}}row[@r='{row}']").get('hidden') == '1'
assert sheet.find(".//{*}c[@r='C4']/{*}v").text == '2500'
for ref, formula, value in [('C5', 'SUBTOTAL(109,C2:C4)', total), ('D5', 'SUM(D2:D4)', '12600')]:
    cell = sheet.find(f".//{{*}}c[@r='{ref}']")
    actual = (cell.findtext('{*}f'), cell.findtext('{*}v'))
    print(ref, actual)
    assert actual == (formula, value)
PY
    exit 0
fi
xdotool key --delay 150 ctrl+a alt+equal
sleep 0.6
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf 'AutoSum: %s\n' "$actual"
test "$actual" = $'5\t1050'
xdotool key ctrl+z
sleep 0.5
# Select B2:D4 including both empty edges.
xdotool mousemove --window "$window" 165 252 click 1
sleep 0.4
xdotool key --delay 150 shift+Right shift+Right shift+Down shift+Down alt+equal
sleep 0.6
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf 'Two-way totals: %s\n' "$actual"
test "$actual" = $'2\t300\t302\n3\t750\t753\n5\t1050\t1055'
xdotool key ctrl+z
sleep 0.5
xdotool mousemove --window "$window" 85 225 click 1
sleep 0.4
xdotool key ctrl+a
sleep 0.4
xdotool mousemove --window "$window" 1345 167
sleep 0.2
xdotool click 1
sleep 0.6
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
grep -Fq '"input": "=SUM(B2:B3)"' "$scratch/book.json"
grep -Fq '"input": "=SUM(C2:C3)"' "$scratch/book.json"
echo 'Both formulas survived XLSX save and reopen.'
cell() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click 1
    sleep 0.35
}
sum_and_check() {
    xdotool key --delay 150 alt+equal
    sleep 0.45
    xdotool key ctrl+c
    sleep 0.4
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Expected $1, copied $result"
    test "$result" = "$1"
}
# A blank D2 has numbers only to its left. D3 then has a number above it.
cell 340 252
sum_and_check 302
cell 340 280
sum_and_check 302
xdotool key ctrl+z
sleep 0.5
cell 165 280
xdotool key shift+Right
sleep 0.3
sum_and_check 753
# A second attempt must leave B3:C3 selected and D3 intact.
cell 165 280
xdotool key shift+Right
sleep 0.3
sum_and_check $'3\t750'
ISOLATED
