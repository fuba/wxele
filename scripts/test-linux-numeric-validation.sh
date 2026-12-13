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
rules = '''<dataValidations count="4">
<dataValidation type="whole" showErrorMessage="1" sqref="L2:L4">
<formula1>1</formula1><formula2>$K2</formula2></dataValidation>
<dataValidation type="whole" showErrorMessage="1" sqref="H2">
<formula1>1</formula1><formula2>10</formula2></dataValidation>
<dataValidation type="decimal" operator="greaterThan" showErrorMessage="1" sqref="I2">
<formula1>0</formula1></dataValidation>
<dataValidation type="textLength" operator="equal" showErrorMessage="1" sqref="J2">
<formula1>2</formula1></dataValidation></dataValidations>'''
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
paste() {
    select_range "${2:-H2:J2}"
    printf '%s' "$1" | xclip -selection clipboard
    sleep 0.3
    xdotool key "${3:-ctrl+v}"
    sleep 0.5
}
paste $'10\t2.5\t東京'
select_range H2
xdotool type --delay 80 '11'
xdotool key Return
sleep 0.5
xdotool key Escape
sleep 0.4
paste $'2.5\t1\t京都'
paste $'1\t0\t大阪'
paste $'2\t3\t東京都'
paste $'8\t5\n4\t3' K2:L3
paste $'9\t6\n2\t3' K2:L3
paste $'9\t6\n2\t3' K2:L3 ctrl+shift+v
select_range K4:L4
xdotool type --delay 80 '7'
xdotool key ctrl+Return
sleep 0.5
select_range H2:H3
xdotool type --delay 80 '=10+1'
xdotool key ctrl+Return
sleep 0.5
xdotool key Escape
sleep 0.4
# The previous edits are still unsaved. An invalid formula must block Save.
cp "$book" "$scratch/original.xlsx"
select_range H2
xdotool type --delay 80 '=10+1'
xdotool key ctrl+s
sleep 1
cmp "$scratch/original.xlsx" "$book"
xdotool key Return
sleep 0.5
xdotool key Escape
sleep 0.5
select_range I2
xdotool type --delay 80 '=5/2'
xdotool key Return
sleep 0.5
save_changed_workbook "$book"
"$1" --inspect "$book" >"$scratch/check.json"
python3 - "$scratch/check.json" "$book" <<'PY'
import sys, json, zipfile
with open(sys.argv[1], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
values = [cells[k]['value'] for k in ['H2','I2','J2']]
print(values)
assert values == ['10','2.5','東京']
assert cells['I2']['input'].startswith('=')
print([(k,cells[k]["value"]) for k in ["K2","L2","K3","L3"]])
assert [cells[k]['value'] for k in ['K2','L2','K3','L3']] == ['8','5','4','3']
assert [cells[k]['value'] for k in ['K4','L4']] == ['7','7']
assert not cells.get('H3', {}).get('input')
with zipfile.ZipFile(sys.argv[2]) as z:
    assert any(b'textLength' in z.read(k) for k in z.namelist() if k.startswith('xl/worksheets/'))
PY
ISOLATED
