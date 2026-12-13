#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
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
click 1355 167
click 1350 218
select_range E3
click 1355 167
click 1350 267
select_range E4
click 1355 167
click 1350 291
select_range F2
click 1355 167
click 1350 218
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
xdotool key ctrl+s
sleep 1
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
ISOLATED
