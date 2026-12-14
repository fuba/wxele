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
python3 - "$scratch" <<'PY'
from pathlib import Path
from zipfile import ZipFile
import sys
root = Path(sys.argv[1])
for mode in ('relative','absolute','missing','external','invalid'):
    target = '/xl/format/cells.xml' if mode=='absolute' else 'format/cells.xml'
    with ZipFile('examples/日付と時刻.xlsx') as src, ZipFile(root/(mode+'.xlsx'),'w') as out:
        for name in src.namelist():
            data = src.read(name)
            if name == 'xl/styles.xml':
                if mode == 'missing':
                    continue
                if mode == 'invalid':
                    data = b'<invalid/>'
                if mode == 'absolute':
                    out.writestr(name,b'<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>')
                name = 'xl/format/cells.xml'
            elif name == 'xl/_rels/workbook.xml.rels':
                link = f'Target="{target}"'
                if mode == 'external':
                    link += ' TargetMode="External"'
                data = data.replace(b'Target="styles.xml"', link.encode())
            elif name == '[Content_Types].xml':
                data = data.replace(b'/xl/styles.xml', b'/xl/format/cells.xml')
            out.writestr(name,data)
PY
binary=$1
snapshot() {
    "$binary" --inspect "$book" >"$scratch/$1.json"
    "$binary" --export-print "$book" "$scratch/$1.pdf"
}
book=examples/日付と時刻.xlsx
snapshot original
for mode in relative absolute; do
    book="$scratch/$mode.xlsx"
    snapshot "$mode"
done
python3 -B - "$scratch" <<'PY'
from pathlib import Path
import sys, json, runpy
root = Path(sys.argv[1])
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
def cells(case):
    return json.loads((root/(case+'.json')).read_text())['content']['Sheets'][0]['cells']
original = cells('original')
assert original['B3']['display']=='2024/01/01'
assert original['B10']['display']=='36:00:00'
for case in ['relative','absolute']:
    actual = cells(case)
    print(case, actual['B3']['display'], actual['B10']['display'])
    assert actual == original
    assert list(commands(root/(case+'.pdf'))) == list(commands(root/'original.pdf'))
PY
# Test actual producer files as well as the application-generated date sheet.
python3 -B - "$scratch" "$binary" <<'PY'
import json, runpy, subprocess, sys
from pathlib import Path
from zipfile import ZipFile
root = Path(sys.argv[1])
binary = sys.argv[2]
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
for source in [Path('examples/見積書.xlsx'), Path('research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx')]:
    edited = root/source.name
    with ZipFile(source) as src, ZipFile(edited,'w') as out:
        for name in src.namelist():
            data = src.read(name)
            if name == 'xl/styles.xml':
                name = 'xl/format/cells.xml'
            elif name == 'xl/_rels/workbook.xml.rels':
                assert b'Target="styles.xml"' in data
                data = data.replace(b'Target="styles.xml"', b'Target="format/cells.xml"')
            elif name == '[Content_Types].xml':
                data = data.replace(b'/xl/styles.xml', b'/xl/format/cells.xml')
            out.writestr(name,data)
    def inspect(path):
        book = json.loads(subprocess.check_output([binary,'--inspect', path]))
        pdf = root/(path.name+('.before.pdf' if path == source else '.after.pdf'))
        subprocess.run([binary,'--export-print',path,pdf],check=True)
        return [sheet['cells'] for sheet in book['content']['Sheets']], list(commands(pdf))
    assert inspect(source) == inspect(edited), source.name
    print(source.name, 'cells and print commands match')
PY
for mode in missing invalid external; do
    if "$binary" --inspect "$scratch/$mode.xlsx" >/dev/null 2>"$scratch/error"; then exit 1; fi
    grep 'ブック書式' "$scratch/error"
done
book="$scratch/relative.xlsx"
"$binary" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 800
sleep 1
xdotool key --delay 150 ctrl+Home Down Down Right ctrl+b
sleep .6
save_changed_workbook "$book"
snapshot edited
python3 -B - "$scratch" <<'PY'
from pathlib import Path
from zipfile import ZipFile
import sys, json, runpy, xml.etree.ElementTree as ET
root = Path(sys.argv[1])
cells = json.loads((root/'edited.json').read_text())['content']['Sheets'][0]['cells']
assert cells['B3']['style']['bold']
assert cells['B3']['display']=='2024/01/01'
assert cells['B10']['display']=='36:00:00'
with ZipFile(root/'relative.xlsx') as saved, ZipFile('examples/日付と時刻.xlsx') as original:
    assert 'xl/styles.xml' not in saved.namelist()
    assert saved.read('xl/format/cells.xml') != original.read('xl/styles.xml')
    rels = ET.fromstring(saved.read('xl/_rels/workbook.xml.rels'))
    assert [e.get('Target') for e in rels if e.get('Type','').endswith('/styles')]==['format/cells.xml']
    types = ET.fromstring(saved.read('[Content_Types].xml'))
    assert [e.get('PartName') for e in types if e.get('ContentType','').endswith('.styles+xml')]==['/xl/format/cells.xml']
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
text = ''.join(x for x in commands(root/'edited.pdf') if isinstance(x,str))
assert '2024/01/01' in text and '36:00:00' in text, text
print('Bold edit, date and elapsed time survived save, reload and PDF export')
PY
ISOLATED
