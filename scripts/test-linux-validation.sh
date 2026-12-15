#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book=$scratch/orders.xlsx
python3 - "$book" <<'PY'
import sys, zipfile
rules = '''<dataValidations count="2">
<dataValidation type="list" showErrorMessage="1" error="地域を選択してください" sqref="E2:E4">
<formula1>"東京,大阪,京都,00123,=1+2"</formula1></dataValidation>
<dataValidation type="list" showErrorMessage="1" sqref="F2:F4">
<formula1>$A$2:$A$4</formula1></dataValidation></dataValidations>'''
with zipfile.ZipFile('examples/売上集計.xlsx') as src, zipfile.ZipFile(sys.argv[1], 'w') as dst:
    for key in src.namelist():
        data = src.read(key)
        if key.startswith('xl/worksheets/'):
            data = data.replace(b'<printOptions', rules.encode() + b'<printOptions')
        dst.writestr(key, data)
PY
"$1" --open "$book" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click 1
    sleep 0.4
}
select_range() {
    click 60 167
    xdotool key ctrl+a
    xdotool type --delay 100 "$1"
    xdotool key Return
    sleep 0.4
}
select_range E2
click 1255 167
click 1250 218
select_range E3
click 1255 167
click 1250 267
select_range E4
click 1255 167
click 1250 291
select_range F2
click 1255 167
click 1250 218
select_range E2
xdotool type --delay 80 'Unknown'
xdotool key Return
sleep 0.5
xdotool key Escape
sleep 0.5
# The first column accepts 00123, but the second requires a product.
select_range E2:F2
xdotool type --delay 80 '00123'
xdotool key ctrl+Return
sleep 0.5
xdotool key Escape
sleep 0.5
# A rejected two-column operation must leave both values untouched.
check_pair() {
    select_range E2:F2
    xdotool key ctrl+c
    sleep 0.4
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf 'Read back: %s\n' "$actual"
    test "$actual" = "$1"
}
original=$'大阪\t中文 / 한국어'
check_pair "$original"
# F2 accepts a product, so copying the city from E2 must be rejected.
select_range F2
xdotool key ctrl+r
sleep 0.5
check_pair "$original"
printf '東京\tInvalid' | xclip -selection clipboard
sleep 0.3
xdotool key ctrl+v
sleep 0.5
check_pair "$original"
xdotool key ctrl+r
sleep 0.5
check_pair "$original"
printf '京都\tTiếng Việt' | xclip -selection clipboard
sleep 0.3
xdotool key ctrl+v
sleep 0.5
check_pair $'京都\tTiếng Việt'
xdotool key ctrl+z
sleep 0.5
check_pair "$original"
save_changed_workbook "$book"
"$1" --inspect "$book" >"$scratch/book.json"
python3 - "$book" "$scratch/book.json" <<'PY'
import json, sys, zipfile, xml.etree.ElementTree as ET
with open(sys.argv[2], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
expected = dict(E2='大阪', E3='00123', E4='=1+2', F2='中文 / 한국어')
actual = {k: cells.get(k, {}).get('display') for k in expected}
print(actual)
assert actual == expected
assert cells['E4']['input'].startswith("'")
with zipfile.ZipFile(sys.argv[1]) as z:
    root = ET.fromstring(z.read('xl/worksheets/wxele-sheet1.xml'))
    rules = root.findall('.//{*}dataValidation')
    assert [r.get('sqref') for r in rules] == ['E2:E4','F2:F4']
    assert rules[1].findtext('{*}formula1') == '$A$2:$A$4'
PY
kill "$app"
wait "$app" || true
# Moving a source without validation is safe when only literal lists exist.
python3 - "$book" "$scratch/cut.xlsx" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], 'w') as out:
    for name in src.namelist():
        data = src.read(name)
        if name.startswith('xl/worksheets/'):
            data = data.replace(b'$A$2:$A$4', b'"A,B"')
        out.writestr(name, data)
PY
export XDG_STATE_HOME="$scratch/cut-state"
"$1" --open "$scratch/cut.xlsx" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
select_range A2
xdotool key ctrl+x
sleep 0.4
select_range E2
xdotool key ctrl+v
sleep 0.5
select_range G2
xdotool key ctrl+v
sleep 0.5
save_changed_workbook "$scratch/cut.xlsx"
"$1" --inspect "$scratch/cut.xlsx" >"$scratch/cut.json"
python3 - "$scratch/cut.json" <<'PY'
import sys, json
with open(sys.argv[1], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
print({k:cells.get(k, {}).get('display') for k in ['A2','E2','G2']})
assert not cells.get('A2', {}).get('input')
assert cells['E2']['display'] == '大阪'
assert cells['G2']['display'] == '日本語 🦀'
PY
ISOLATED
