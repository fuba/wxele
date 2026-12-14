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
book="$scratch/list.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
with zipfile.ZipFile('examples/見積書.xlsx') as src, zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED) as dest:
    for name in src.namelist():
        data = src.read(name)
        if name.startswith('xl/worksheets/') and name.endswith('.xml'):
            rows = ''.join(f'<row r="{r}" x:key="{r}"><c r="A{r}" t="inlineStr"><is><t>商品{r}</t></is></c>'
                           f'<c r="B{r}" x:sku="品番{r}"><v>{r}</v></c><c r="C{r}"><v>{2*r}</v></c></row>'
                           for r in range(1, 12001))
            data = ('<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
                    'xmlns:x="urn:wxele-fixture"><sheetData>'+rows+'</sheetData></worksheet>').encode()
        dest.writestr(name, data)
PY
"$1" --open "$book" &
app=$!
window=$(timeout 30 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1.5
xdotool key --delay 150 ctrl+Home 7 7 Return
sleep 0.7
start=$(date +%s%3N)
save_changed_workbook "$book"
echo "12000 rows / 36000 cells save (including key events and polling): $(( $(date +%s%3N) - start )) ms"
python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as src:
    tree = ET.fromstring(src.read('xl/worksheets/wxele-sheet1.xml'))
rows = tree.findall('{*}sheetData/{*}row')
assert len(rows) == 12000
for r, row in enumerate(rows, 1):
    assert row.get('{urn:wxele-fixture}key') == str(r)
    a,b,c = row.findall('{*}c')
    assert a.get('r') == f'A{r}' and b.get('r') == f'B{r}' and c.get('r') == f'C{r}'
    if r == 1:
        assert a.findtext('{*}v') == '77'
    else:
        assert a.findtext('{*}is/{*}t') == f'商品{r}'
    assert b.get('{urn:wxele-fixture}sku') == f'品番{r}'
    assert b.findtext('{*}v') == str(r) and c.findtext('{*}v') == str(2*r)
print('All source rows, extension attributes and cell values verified')
PY
ISOLATED
