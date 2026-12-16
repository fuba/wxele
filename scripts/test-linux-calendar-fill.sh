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
kind=${2:-calendar}
python3 - "$book" "$kind" <<'PY'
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
    filtered = sys.argv[2] == "filtered"
    auto = ''
    if filtered:
        rows = '<row r="1">' + ''.join(f'<c r="{col}1" t="inlineStr"><is><t>{col}</t></is></c>' for col in 'ABCDEF') + '</row>'
        auto = '<autoFilter ref="A1:F8"><filterColumn colId="5"><filters><filter val="1"/></filters></filterColumn></autoFilter>'
    for row in (range(2,9) if filtered else range(1,6)):
        values = ''
        if sys.argv[2] == "edge":
            if row == 1:
                values = '<c r="A1" t="inlineStr"><is><t>商品008</t></is></c><c r="B1"><f>ROW(A1)+$F$1</f><v>2</v></c>'
        elif filtered or sys.argv[2] == "labels":
            if row == (2 if filtered else 1):
                for col,label in zip("ABCDE", ["商品008", "第０９号", "ID-2026-099", "5個", "月曜日"]):
                    values += f'<c r="{col}{row}" t="inlineStr"><is><t>{label}</t></is></c>'
        elif row <= 2:
            day, weekday = [('2024-01-31','土曜日'), ('2024-02-29','日曜日')][row-1]
            values = f'<c r="A{row}" t="d"><v>{day}</v></c><c r="B{row}" t="inlineStr"><is><t>{weekday}</t></is></c>'
            for col, label in [('C',f'{10+row}月'), ('D',f'2024年度第{2+row}四半期'), ('E',f'2024年{10+row}月')]:
                values += f'<c r="{col}{row}" t="inlineStr"><is><t>{label}</t></is></c>'
        if filtered and row in (3,5):
            rows += f'<row r="{row}" hidden="1"><c r="A{row}" t="inlineStr"><is><t>保留</t></is></c><c r="F{row}"><v>0</v></c></row>'
        else:
            rows += f'<row r="{row}">{values}<c r="F{row}"><v>{1 if filtered else row}</v></c></row>'

    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}"><sheetData>{rows}</sheetData>{auto}</worksheet>')
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1440 900
sleep 1
select_seeds() {
    xdotool key ctrl+Home
    if [[ $kind == filtered ]]; then xdotool key Down; fi
    if [[ $kind == edge ]]; then xdotool key shift+Right; return; fi
    xdotool key --delay 180 shift+Right shift+Right shift+Right shift+Right
    if [[ $kind == calendar ]]; then xdotool key shift+Down; fi
}
select_seeds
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
if [[ $kind == edge ]]; then
    xdotool mousedown 1 sleep .2 mousemove --window "$window" "$hx" 400 sleep .2 mousemove --window "$window" "$hx" 890
    sleep 4
    # Confirm the address tag is painted above the bottom edge, with visible ink.
    python3 - "$window" "$hx" <<'PY'
import ctypes as c,sys
x=c.CDLL('libX11.so.6')
x.XOpenDisplay.restype=x.XGetImage.restype=c.c_void_p
d=c.c_void_p(x.XOpenDisplay(None))
im=c.c_void_p(x.XGetImage(d,int(sys.argv[1]),int(sys.argv[2]),780,180,110,-1,2))
assert im.value
pixels={(i,j):x.XGetPixel(im,i,j)&0xffffff for j in range(110) for i in range(180)}
tag=[p for p,color in pixels.items() if color==0x156548]
assert len(tag)>700, len(tag)
xs,ys=zip(*tag)
assert any(pixels[i,j]==0xffffff for i in range(min(xs)+3,max(xs)-3) for j in range(min(ys)+3,max(ys)-3))
PY
    xdotool mouseup 1
    sleep 1
    xdotool key --delay 450 ctrl+z ctrl+y
else
    xdotool click --repeat 2 --delay 100 1
fi
sleep 0.6
xdotool key ctrl+s
sleep 1
"$1" --inspect "$book" > "$scratch/result.json"
python3 - "$scratch/result.json" "$kind" <<'PY'
import datetime,json,sys
cells=json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
if sys.argv[2] == 'edge':
    last=max(int(k[1:]) for k in cells if k.startswith("B") and cells[k]["input"])
    print("Filled through row",last)
    assert last>90
    for row in range(1,last+1):
        assert cells[f'A{row}']['display']==f'商品{row+7:03}', row
        formula=cells[f'B{row}']
        assert formula['input']==f'=ROW(A{row})+$F$1' and formula['value']==str(row+1), formula
    sys.exit(0)
for i in range(1,6):
    print(i,[(cells.get(k+str(i),{}).get('input'),cells.get(k+str(i),{}).get('display')) for k in 'ABCDE'])
if sys.argv[2] in ('labels','filtered'):
    visible = [1,2,3,4,5]
    if sys.argv[2] == 'filtered':
        visible = [2,4,6,7,8]
        for hidden in (3,5):
            assert cells[f'A{hidden}']['input'] == '保留'
            assert not cells.get(f'B{hidden}',{}).get('input')
    for row,actual in enumerate(visible,1):
        expected = [f'商品{7+row:03}', '第'+f'{8+row:02}'.translate(str.maketrans('0123456789','０１２３４５６７８９'))+'号',
                    f'ID-2026-{98+row:03}', '5個', '月火水木金'[row-1]+'曜日']
        assert [cells[k+str(actual)]['display'] for k in 'ABCDE'] == expected, expected
    sys.exit(0)
for row,day,weekday in [(3,'2024-03-31','月曜日'),(4,'2024-04-30','火曜日'),(5,'2024-05-31','水曜日')]:
    assert cells[f'B{row}']['display']==weekday
    assert cells[f'C{row}']['display']==f'{row-2}月'
    assert cells[f'D{row}']['display']==f'2025年度第{row-2}四半期'
    assert cells[f'E{row}']['display']==f'2025年{row-2}月'
    assert cells[f'A{row}']['display']==day
    assert float(cells[f'A{row}']['input'])==(datetime.date.fromisoformat(day)-datetime.date(1899,12,30)).days
PY
if [[ $kind == edge ]]; then exit 0; fi
# Reuse the same seed cells and explicitly request a plain repeated copy.
xdotool key ctrl+z
sleep .4
select_seeds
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
python3 - "$scratch/repeat.json" "$kind" <<'PY'
import json, sys
cells=json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
if sys.argv[2] == 'filtered':
    for k in 'ABCDE':
        for row in (4,6):
            assert cells[f'{k}{row}']['display']==cells[k+'2']['display'], (k,row)
        assert not cells.get(k+'7',{}).get('input')
    assert cells['A3']['input']==cells['A5']['input']=='保留'
    sys.exit(0)
seeds = 1 if sys.argv[2] == 'labels' else 2
for k in 'ABCDE':
    for row in [1,2]:
        assert cells[f'{k}{row+seeds}']['display']==cells[f'{k}{min(row,seeds)}']['display'], (k,row)
    assert not cells.get(k+str(seeds+3),{}).get('input')
print('Undo and Ctrl-drag kept the original seed values.')
PY
ISOLATED
