#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/calendar.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
rels = "http://schemas.openxmlformats.org/package/2006/relationships"
with zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as z:
    z.writestr('[Content_Types].xml', '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
    <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>''')
    z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
    z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
    z.writestr('xl/workbook.xml', f'<workbook xmlns="{s}" xmlns:r="{r}"><sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets></workbook>')
    rows = ''
    for row in range(1,6):
        values = ''
        if row <= 2:
            day, weekday = [('2024-01-31','土曜日'), ('2024-02-29','日曜日')][row-1]
            values = f'<c r="A{row}" t="d"><v>{day}</v></c><c r="B{row}" t="inlineStr"><is><t>{weekday}</t></is></c>'
            for col, label in [('C',f'{10+row}月'), ('D',f'2024年度第{2+row}四半期'), ('E',f'2024年{10+row}月')]:
                values += f'<c r="{col}{row}" t="inlineStr"><is><t>{label}</t></is></c>'
        rows += f'<row r="{row}">{values}<c r="F{row}"><v>{row}</v></c></row>'
    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}"><sheetData>{rows}</sheetData></worksheet>')
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1440 900
sleep 1
xdotool key --delay 180 ctrl+Home shift+Right shift+Right shift+Right shift+Right shift+Down
sleep 0.5
read -r hx hy < <(python3 - "$window" <<'PY'
import ctypes as c,sys
x=c.CDLL('libX11.so.6')
x.XOpenDisplay.restype=x.XGetImage.restype=c.c_void_p
d=c.c_void_p(x.XOpenDisplay(None))
im=c.c_void_p(x.XGetImage(d,int(sys.argv[1]),0,150,600,300,-1,2))
assert im.value
green={(i,j) for j in range(300) for i in range(600) if (x.XGetPixel(im,i,j)&0xffffff)==0x148c6e}
handles=[(i,j) for i,j in green if all((i+a,j+b) in green for a in range(-2,3) for b in range(-2,3))]
i,j=max(handles,key=lambda p:(p[1],p[0]))
print(i,j+150)
PY
)
echo "Fill handle $hx $hy"
xdotool mousemove --window "$window" "$hx" "$hy"
sleep 0.3
xdotool click --repeat 2 --delay 100 1
sleep 0.6
xdotool key ctrl+s
sleep 1
"$1" --inspect "$book" > "$scratch/result.json"
python3 - "$scratch/result.json" <<'PY'
import datetime,json,sys
cells=json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
for i in range(1,6):
    print(i,[(cells.get(k+str(i),{}).get('input'),cells.get(k+str(i),{}).get('display')) for k in 'ABCDE'])
for row,day,weekday in [(3,'2024-03-31','月曜日'),(4,'2024-04-30','火曜日'),(5,'2024-05-31','水曜日')]:
    assert cells[f'B{row}']['display']==weekday
    assert cells[f'C{row}']['display']==f'{row-2}月'
    assert cells[f'D{row}']['display']==f'2025年度第{row-2}四半期'
    assert cells[f'E{row}']['display']==f'2025年{row-2}月'
    assert cells[f'A{row}']['display']==day
    assert float(cells[f'A{row}']['input'])==(datetime.date.fromisoformat(day)-datetime.date(1899,12,30)).days
PY
# Reuse the same two seed rows and explicitly request a plain repeated copy.
xdotool key --delay 250 ctrl+z ctrl+Home shift+Right shift+Right shift+Right shift+Right shift+Down
sleep 0.5
xdotool mousemove --window "$window" "$hx" "$hy"
xdotool keydown ctrl
sleep 0.2
xdotool mousedown 1
sleep 0.2
xdotool mousemove --window "$window" "$hx" "$((hy+30))"
sleep 0.4
xdotool mouseup 1
sleep 0.2
xdotool keyup ctrl
sleep 0.4
xdotool key ctrl+s
sleep 1
"$1" --inspect "$book" > "$scratch/repeat.json"
python3 - "$scratch/repeat.json" <<'PY'
import json, sys
cells=json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
for k in 'ABCDE':
    for row in [1,2]:
        assert cells[f'{k}{row+2}']['display']==cells[f'{k}{row}']['display'], (k,row)
    assert not cells.get(k+'5',{}).get('input')
print('Undo and Ctrl-drag kept the original dates and weekdays.')
PY
ISOLATED
