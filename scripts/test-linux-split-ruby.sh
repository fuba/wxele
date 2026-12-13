#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
python3 - "$scratch/names.xlsx" <<'PY'
import sys, zipfile
sheet = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData><row r="1"><c r="A1" t="inlineStr" ph="1"><is>
<r><rPr><b/></rPr><t>山田</t></r><r><t>,</t></r><r><rPr><i/></rPr><t>花子</t></r>
<rPh sb="0" eb="2"><t>やまだ</t></rPh><rPh sb="3" eb="5"><t>はなこ</t></rPh>
<phoneticPr fontId="0" type="Hiragana" alignment="center"/>
</is></c></row></sheetData></worksheet>"""
with zipfile.ZipFile("examples/売上集計.xlsx") as source, zipfile.ZipFile(sys.argv[1],"w") as dest:
    for name in source.namelist():
        dest.writestr(name, sheet if name == "xl/worksheets/wxele-sheet1.xml" else source.read(name))
PY
"$binary" --open "$scratch/names.xlsx" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool click 1
    sleep 0.45
}
click 800 55
click 777 80
# Fill the next two rows from the split result, then inspect the saved file.
xdotool key --delay 150 ctrl+Home shift+Right shift+Down shift+Down
sleep 0.4
click 1022 63
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/names.xlsx" >"$scratch/names.json"
python3 - "$scratch/names.json" <<'PY'
import json, sys
cells=json.load(open(sys.argv[1], encoding='utf8'))['content']['Sheets'][0]['cells']
for address, value, reading, emphasis in [('A1','山田','やまだ','bold'),('B1','花子','はなこ','italic')]:
    cell=cells[address]
    print(address, cell['input'], cell.get('phonetic_runs'))
    assert cell['input']==value and cell['show_phonetic']
    assert cell['phonetic_runs']==[dict(start=0,end=2,text=reading)]
    assert any(run[emphasis] for run in cell['rich_text_runs'])
    for row in ('2', '3'):
        copied=cells[address[0]+row]
        for key in ('input','show_phonetic','phonetic_runs','phonetic_type','phonetic_alignment','rich_text_runs'):
            assert copied.get(key)==cell.get(key), (address, row, key, copied.get(key), cell.get(key))
PY
ISOLATED
