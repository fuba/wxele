#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/criteria.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
rels = "http://schemas.openxmlformats.org/package/2006/relationships"
formula = 'OFFSET(帳票!$B$1,0,0,1+COUNTIFS(帳票!$C:$C,帳票!$A$1,帳票!$D:$D,"&gt;0"),1)'
with zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as z:
    z.writestr('[Content_Types].xml', '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
    <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>''')
    z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
    z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
    z.writestr('xl/workbook.xml', f'<workbook xmlns="{s}" xmlns:r="{r}"><sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">{formula}</definedName></definedNames></workbook>')
    rows = ''
    for i, (label, group, amount) in enumerate([('表題',1,5), ('一',2,4), ('二',2,8), ('三',2,0)], 1):
        control = '<c r="A1"><v>1</v></c>' if i == 1 else ''
        rows += f'<row r="{i}">{control}<c r="B{i}" t="inlineStr"><is><t>{label}</t></is></c><c r="C{i}"><v>{group}</v></c><c r="D{i}"><v>{amount}</v></c></row>'
    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}"><sheetData>{rows}</sheetData></worksheet>')
PY
"$1" --export-print "$book" "$scratch/before.pdf"
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool key --delay 200 ctrl+Home 2 Return ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/after.pdf"
python3 -B - "$scratch" <<'PY'
from pathlib import Path
import runpy,sys,zipfile,xml.etree.ElementTree as ET
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
root = Path(sys.argv[1])
with zipfile.ZipFile(root/'criteria.xlsx') as z:
    sheet = ET.fromstring(z.read('xl/worksheets/sheet1.xml'))
    assert sheet.find('.//{*}c[@r="A1"]/{*}v').text == '2'
    assert 'COUNTIFS(' in ET.fromstring(z.read('xl/workbook.xml')).find('.//{*}definedName').text
for name, expected in [('before','表題一'),('after','表題一二')]:
    text = ''.join(x for x in commands(root/(name+'.pdf')) if isinstance(x,str))
    print(name,text)
    assert text == expected, text
PY
ISOLATED
