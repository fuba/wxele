#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
for mode in COUNTIFS MAXIFS MINIFS LOOKUP XMATCH AGGREGATE CEILING.MATH FLOOR.PRECISE; do
book="$scratch/$mode.xlsx"
python3 - "$book" "$mode" <<'PY'
import sys, zipfile
s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
rels = "http://schemas.openxmlformats.org/package/2006/relationships"
formula = 'OFFSET(帳票!$B$1,0,0,1+COUNTIFS(帳票!$C:$C,帳票!$A$1,帳票!$D:$D,"&gt;0"),1)'
mode = sys.argv[2]
if mode in ('MAXIFS', 'MINIFS'):
    formula = f'OFFSET(帳票!$B$1,0,0,_xlfn.{mode}(帳票!$E:$E,帳票!$C:$C,帳票!$A$1,帳票!$D:$D,"&gt;0"),1)'
elif mode == 'CEILING.MATH':
    formula = 'OFFSET(帳票!$B$1,0,0,_xlfn.CEILING.MATH(帳票!$A$1*1.5,1),1)'
elif mode == 'FLOOR.PRECISE':
    formula = 'OFFSET(帳票!$B$1,0,0,1+_xlfn.FLOOR.PRECISE(帳票!$A$1+0.5),1)'
elif mode == 'AGGREGATE':
    formula = 'OFFSET(帳票!$B$1,0,0,_xlfn.AGGREGATE(9,3,帳票!$A:$A),1)'
elif mode == 'LOOKUP':
    formula = 'OFFSET(帳票!$B$1,0,0,LOOKUP(2,1/(帳票!$A:$A&lt;&gt;""),ROW(帳票!$A:$A)),1)'
elif mode == 'XMATCH':
    formula = 'OFFSET(帳票!$B$1,0,0,_xlfn.XMATCH(TRUE,帳票!$A:$A&lt;&gt;"",0,-1),1)'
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
        if mode == 'AGGREGATE' and i > 1:
            control = {
                2: '<c r="A2" t="e"><v>#N/A</v></c>',
                3: '<c r="A3"><f>SUBTOTAL(9,A1:A1)</f><v>1</v></c>',
                4: '<c r="A4"><v>1</v></c>',
            }[i]
        height = ([2, 4, 3, 1] if mode == 'MINIFS' else [2, 1, 3, 4])[i-1]
        rows += f'<row r="{i}">{control}<c r="B{i}" t="inlineStr"><is><t>{label}</t></is></c><c r="C{i}"><v>{group}</v></c><c r="D{i}"><v>{amount}</v></c><c r="E{i}"><v>{height}</v></c></row>'
    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}"><sheetData>{rows}</sheetData></worksheet>')
PY
mkdir "$scratch/$mode"
if [[ -n ${2:-} ]]; then cp "$book" "$scratch/$mode/original.xlsx"; fi
"$1" --export-print "$book" "$scratch/$mode/before.pdf"
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool key ctrl+Home
if [[ "$mode" == LOOKUP || "$mode" == XMATCH ]]; then
    # A2 stays empty. A3 is numeric zero and must still extend the print area.
    xdotool key --delay 200 Down Down 0
else
    xdotool key 2
fi
xdotool key --delay 200 Return ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/$mode/after.pdf"
python3 -B - "$scratch" "$mode" <<'PY'
from pathlib import Path
import runpy,sys,zipfile,xml.etree.ElementTree as ET
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
root = Path(sys.argv[1])
mode = sys.argv[2]
with zipfile.ZipFile(root/(mode+'.xlsx')) as z:
    sheet = ET.fromstring(z.read('xl/worksheets/sheet1.xml'))
    cell, value = ('A1','2') if mode not in ('LOOKUP', 'XMATCH') else ('A3','0')
    assert sheet.find('.//{*}c[@r="'+cell+'"]/{*}v').text == value
    assert mode+'(' in ET.fromstring(z.read('xl/workbook.xml')).find('.//{*}definedName').text
for name, expected in [('before','表題一' if mode not in ('LOOKUP', 'XMATCH') else '表題'),('after','表題一二')]:
    text = ''.join(x for x in commands(root/mode/(name+'.pdf')) if isinstance(x,str))
    print(mode,name,text)
    assert text == expected, text
PY
kill "$app"
wait "$app" || true
app=
# Keep both versions for independent rendering by other builds on request.
if [[ -n ${2:-} ]]; then
    (set -C; cat "$scratch/$mode/original.xlsx" > "$2/$mode-before.xlsx"
     cat "$book" > "$2/$mode-after.xlsx")
fi
done
ISOLATED
