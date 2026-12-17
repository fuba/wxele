#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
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
input="$scratch/input.csv"
if [[ ${2:-} == links ]]; then
    input="$scratch/links.xlsx"
    PYTHONPATH=scripts python3 -B -c 'import grid_links_fixture as g, sys; g.create(sys.argv[1])' "$input"
fi
"$binary" --open "$input" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
select_block() {
    xdotool key --delay 90 ctrl+Home Down Right Right Right shift+Right shift+Down
    sleep 0.4
}
check() {
    xdotool key ctrl+c
    sleep 0.4
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf '%s\n' "$actual"
    test "$actual" = "$1"
}
if [[ ${2:-} == links ]]; then
    xdotool key --delay 250 ctrl+Home ctrl+bracketleft ctrl+shift+bracketright ctrl+i
    xdotool key --delay 250 ctrl+Home ctrl+bracketleft ctrl+shift+bracketright ctrl+shift+bracketleft
    xdotool key --delay 250 ctrl+b ctrl+bracketright ctrl+i
    xdotool key --delay 250 ctrl+Home Down ctrl+bracketleft ctrl+i
    xdotool key --delay 250 ctrl+Home Down Right ctrl+bracketleft ctrl+i
    xdotool key --delay 250 ctrl+Home F8 Right Down F8 ctrl+u
    sleep .5
    save_changed_workbook "$input"
    PYTHONPATH=scripts python3 -B -c 'import grid_links_fixture as g, sys; g.verify(*sys.argv[1:])' "$binary" "$input"
    exit 0
fi
if [[ ${2:-} == trail ]]; then
    xdotool key --delay 140 ctrl+Home Right Right Right
    xdotool type --delay 100 '=SUM(C2:C3,B2,B2,B3)'
    xdotool key --delay 180 Return Up ctrl+bracketleft
    sleep .5
    check $'300\n750'
    for value in 2 3; do
        xdotool key --delay 180 ctrl+shift+bracketright
        sleep .5
        check "$value"
    done
    xdotool key --delay 180 ctrl+shift+bracketleft
    sleep .5
    check 2
    xdotool key --delay 180 ctrl+bracketright
    sleep .5
    check 1057
    exit 0
fi
if [[ ${2:-} == references ]]; then
    xdotool key --delay 140 ctrl+Home Right Right Right
    xdotool type --delay 100 '=SUM(C2:C3)'
    xdotool key --delay 150 Return Up ctrl+bracketleft
    sleep .5
    check $'300\n750'
    xdotool key --delay 150 ctrl+bracketright
    sleep .5
    check '1050'
    exit 0
fi
if [[ ${2:-} == extend ]]; then
    # Start at C3. Extend back to A1 by mouse, then shrink to A2 by keyboard.
    xdotool key --delay 140 ctrl+Home Right Right Down Down F8
    sleep .4
    xdotool mousemove --window "$window" 80 235 sleep .2 click 1
    sleep .4
    xdotool key --delay 140 Down Escape
    sleep .4
    check $'鉛筆\t2\t300\n手帳\t3\t750'
    # Repeated F8 exits without losing the current selection. The next
    # unmodified click should select a single cell.
    xdotool key --delay 140 ctrl+Home F8 Right Down F8
    sleep .4
    check $'商品\t数量\n鉛筆\t2'
    xdotool mousemove --window "$window" 80 235 sleep .2 click 1
    sleep .4
    check '商品'
    exit 0
fi

select_block
xdotool type --delay 90 'Ready'
sleep 0.3
xdotool key ctrl+Return
sleep 0.6
check $'Ready\tReady\nReady\tReady'
xdotool key ctrl+z
sleep 0.5
select_block
xdotool type --delay 90 '=B2*2'
sleep 0.3
xdotool key ctrl+Return
sleep 0.6
check $'4\t600\n6\t1500'
xdotool key ctrl+z
sleep 0.5
xdotool key ctrl+y
sleep 0.5
select_array() {
    xdotool key --delay 100 ctrl+Home Down Right Right Right Right Right shift+Down
    sleep 0.4
}
select_array
xdotool type --delay 90 '=B2:B3*C2:C3'
sleep 0.3
xdotool key ctrl+shift+Return
sleep 0.7
check $'600\n2250'
xdotool key Delete
sleep 0.5
xdotool key ctrl+z
sleep 0.5
select_array
check $'600\n2250'
save_changed_workbook "$scratch/book.xlsx"
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
for ref in B2 C2 B3 C3; do
    grep -Fq "\"input\": \"=$ref*2\"" "$scratch/book.json"
done
python3 - "$scratch/book.xlsx" "$scratch/book.json" <<'PY'
import json, sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = next(p for p in z.namelist() if p.startswith('xl/worksheets/') and p.endswith('.xml'))
    xml = ET.fromstring(z.read(sheet))
    cells = {c.get('r'): c for c in xml.findall('.//{*}c')}
    master = cells['F2'].find('{*}f')
    assert master.get('t') == 'array' and master.get('ref') == 'F2:F3'
    assert master.text == 'B2:B3*C2:C3'
    assert cells['F3'].find('{*}f') is None
    assert cells['F3'].findtext('{*}v') == '2250'
cells = json.load(open(sys.argv[2], encoding='utf-8'))['content']['Sheets'][0]['cells']
assert cells['F2']['display'] == '600' and cells['F3']['display'] == '2250'
print('Both individual formulas and an array survived undo and XLSX reload.')
PY
kill "$app"
wait "$app" || true
launch_saved() {
    "$binary" --open "$scratch/book.xlsx" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    sleep 1
    select_array
}
launch_saved
xdotool type --delay 90 '=B2:B3*10'
sleep 0.4
xdotool key ctrl+shift+Return
sleep 0.7
check $'20\n30'
save_changed_workbook "$scratch/book.xlsx"
kill "$app"
wait "$app" || true
launch_saved
check $'20\n30'
# Copy F2:F3 to G2:G3, shifting quantity B to price C. Move the
# result to H2:H3 without shifting that reference a second time.
xdotool key --delay 170 ctrl+Home Down Right Right Right Right Right Right ctrl+v
sleep 0.8
select_array
xdotool key --delay 140 ctrl+Home Down Right Right Right Right Right Right shift+Down
sleep 0.4
check $'3000\n7500'
xdotool key ctrl+x
sleep 0.6
xdotool key --delay 140 ctrl+Home Down Right Right Right Right Right Right Right ctrl+v
sleep 0.8
save_changed_workbook "$scratch/book.xlsx"
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/moved.json"
python3 - "$scratch/moved.json" <<'PY'
import json, sys
sheet = json.load(open(sys.argv[1], encoding='utf-8'))['content']['Sheets'][0]
assert sheet['result_ranges'] == {'F2': [2,6,3,6], 'H2': [2,8,3,8]}, sheet.get('result_ranges')
assert sheet['cells']['H2']['input'] == '=C2:C3*10'
assert sheet['cells']['H3']['display'] == '7500'
print("Copied and moved a complete array with adjusted references.")
PY
# Insert a row above both arrays, then remove it using the row header.
row_command() {
    xdotool mousemove --window "$window" 20 244 click 3
    sleep 0.4
    xdotool key --delay 160 Home "$@" Return
    sleep 0.8
    save_changed_workbook "$scratch/book.xlsx"
}
row_command
"$binary" --inspect "$scratch/book.xlsx" > "$scratch/inserted.json"
python3 - "$scratch/inserted.json" <<'PY'
import json, sys
s = json.load(open(sys.argv[1], encoding='utf8'))['content']['Sheets'][0]
print("Inserted row:", s.get("result_ranges"))
assert s["result_ranges"] == {"F3":[3,6,4,6], "H3":[3,8,4,8]}
assert s["cells"]["F3"]["input"] == "=B3:B4*10"
assert s["cells"]["H4"]["value"] == "7500"
PY
row_command Down
select_array
xdotool key Delete
sleep 0.6
save_changed_workbook "$scratch/book.xlsx"
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/cleared.json"
python3 - "$scratch/cleared.json" <<'PY'
import json, sys
sheet = json.load(open(sys.argv[1], encoding="utf-8"))["content"]["Sheets"][0]
assert sheet["result_ranges"] == {"H2": [2,8,3,8]}
for key in ("F2", "F3"):
    assert not sheet["cells"].get(key, {}).get("input")
assert sheet["cells"]["E3"]["display"] == "1500"
print("Replaced and removed the entire array without changing adjacent formulas.")
PY
# Rank two sales amounts in one fixed array and verify the saved result.
select_array
xdotool type --delay 90 '=AGGREGATE(14,6,C2:C3,{1;2})'
sleep .4
xdotool key ctrl+shift+Return
sleep .7
check $'750\n300'
save_changed_workbook "$scratch/book.xlsx"
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/ranked.json"
python3 - "$scratch/ranked.json" <<'PY'
import json, sys
sheet = json.load(open(sys.argv[1], encoding="utf-8"))["content"]["Sheets"][0]
assert sheet["result_ranges"]["F2"] == [2,6,3,6]
assert [sheet["cells"][key]["value"] for key in ("F2", "F3")] == ["750", "300"]
assert "AGGREGATE(" in sheet["cells"]["F2"]["input"]
print("Two ranked results persisted after XLSX reload.")
PY
kill "$app"
wait "$app" || true
cp examples/見積書.xls "$scratch/estimate.xls"
"$binary" --open "$scratch/estimate.xls" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool mousemove --window "$window" 63 167 click 1
sleep 0.3
xdotool key ctrl+a
xdotool type --delay 80 'C13:C15'
xdotool key Return
sleep 0.4
xdotool type --delay 90 '=A13*2'
sleep 0.3
xdotool key ctrl+Return
sleep 0.5
check $'2\n4\n6'
save_changed_workbook "$scratch/estimate.xls"
"$binary" --inspect "$scratch/estimate.xls" >"$scratch/estimate.json"
python3 - "$scratch/estimate.json" <<'CHECK'
import json, sys
with open(sys.argv[1], encoding='utf-8') as book:
    cells = json.load(book)['content']['Sheets'][0]['cells']
print([(k,cells[k]["input"],cells[k]["value"]) for k in ["C13","C14","C15","C9"]])
for i in range(13, 16):
    assert cells[f'C{i}']['input'] in (f'=A{i}*2', f'=(A{i}*2)')
assert cells['C9']['value'] == '132528'
print('XLS quantity formulas and recalculated estimate verified.')
CHECK
ISOLATED
