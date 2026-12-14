#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
book="$scratch/estimate.xlsx"
python3 - "$scratch" <<'PY'
from pathlib import Path
import sys, zipfile, re
root = Path(sys.argv[1])
part = 'xl/strings/items.xml'
table = '''<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:x="urn:other" count="1" uniqueCount="1">
<x:si><x:t>ignored</x:t></x:si>
<si><r><rPr><b/></rPr><t>企画</t></r><r><t>・構成</t></r><rPh sb="0" eb="2"><t>キカク</t></rPh><phoneticPr fontId="0"/></si></sst>'''
with zipfile.ZipFile('examples/見積書.xlsx') as src:
    for mode in ['estimate', 'invalid', 'missing', 'external', 'malformed', 'legacy']:
        with zipfile.ZipFile(root/(mode+'.xlsx'), 'w') as out:
            for name in src.namelist():
                data = src.read(name)
                if name == 'xl/_rels/workbook.xml.rels':
                    target = 'Target="strings/items.xml"'
                    if mode == 'external':
                        target += ' TargetMode="External"'
                    link = '<Relationship Id="shared" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" '+target+'/>'
                    data = data.replace(b'</Relationships>', link.encode()+b'</Relationships>')
                elif name == '[Content_Types].xml':
                    override = f'<Override PartName="/{part}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>'
                    data = data.replace(b'</Types>', override.encode()+b'</Types>')
                elif name.endswith('/wxele-sheet1.xml'):
                    index = 1 if mode == 'invalid' else 0
                    data, n = re.subn(rb'(<c r="B13"[^>]*)t="inlineStr">.*?</c>', rb'\1t="s" ph="1"><v>'+str(index).encode()+b'</v></c>',data)
                    assert n == 1
                out.writestr(name,data)
            if mode != 'missing':
                if mode == 'legacy':
                    out.writestr(part, table.replace(' xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"', ''))
                else:
                    out.writestr(part, '<bad/>' if mode == 'malformed' else table)
PY
snapshot() {
    "$1" --inspect "$book" >"$scratch/$2.json"
    "$1" --export-print "$book" "$scratch/$2.pdf"
    python3 -B - "$scratch/$2.json" "$book" "$2" "$scratch/$2.pdf" <<'PY'
import json, sys, zipfile, runpy, pathlib
sheet = json.load(open(sys.argv[1]))['content']['Sheets'][0]
cell = sheet['cells']['B13']
print(sys.argv[3], cell['input'], cell.get('phonetic_text'))
assert cell['input']=='企画・構成' and cell['phonetic_text']=='キカク'
assert cell['rich_text_runs'][0]['bold'] and cell['show_phonetic']
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
text = ''.join(x for x in commands(pathlib.Path(sys.argv[4])) if isinstance(x, str))
assert 'キカク' in text and '企画・構成' in text.replace('キカク',''), text
assert sheet['cells']['C13']['input'] == ('1' if sys.argv[3]=='before' else '7')
with zipfile.ZipFile(sys.argv[2]) as z:
    assert 'xl/sharedStrings.xml' not in z.namelist()
    assert 'キカク'.encode() in z.read('xl/strings/items.xml')
PY
}
snapshot "$1" before
"$1" --inspect "$scratch/legacy.xlsx" >"$scratch/legacy.json"
python3 - "$scratch/legacy.json" <<'PY'
import json, sys
cell = json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']['B13']
assert cell['input'] == '企画・構成' and cell['phonetic_text'] == 'キカク'
print('Unqualified string table preserved')
PY
for mode in invalid missing external malformed; do
    if "$1" --inspect "$scratch/$mode.xlsx" > /dev/null 2>"$scratch/error"; then exit 1; fi
    grep '共有文字列' "$scratch/error"
    if [[ $mode == invalid || $mode == missing ]]; then grep -q 'B13' "$scratch/error"; fi
done
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 800
sleep 1
xdotool mousemove --window "$window" 63 167 click 1
sleep .3
xdotool key ctrl+a
xdotool type --delay 90 C13
xdotool key --delay 200 Return 7 Return
sleep .6
save_changed_workbook "$book"
snapshot "$1" after
ISOLATED
