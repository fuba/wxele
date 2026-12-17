#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/move.xlsx"
kind=${2:-plain}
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
    dynamic = sys.argv[2] == "freeze-dynamic"
    names = ('<definedNames><definedName name="_xlnm.Print_Titles" localSheetId="0">'
             'OFFSET($1:$2,$A$1-1,0),OFFSET($A:$B,0,$A$1-1)'
             '</definedName></definedNames>') if dynamic else ""
    z.writestr('xl/workbook.xml', f'<workbook xmlns="{s}" xmlns:r="{r}"><sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets>{names}</workbook>')
    rows = ('<row r="1"><c r="A1"><v>7</v></c><c r="B1"><f>A1*3</f><v>21</v></c>'
            '<c r="C1"><f>B1+1</f><v>22</v></c></row>'
            '<row r="2"><c r="A2" t="inlineStr"><is><t>商品</t></is></c></row>')
    if sys.argv[2] == "implicit":
        for i, text in enumerate(("東京", "报价", "견적", "Việt", "😀", "END"), 3):
            rows += f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>{text}</t></is></c></row>'
    merges = ""
    if dynamic or sys.argv[2] == "freeze-print":
        rows = ""
        for row in range(1,5):
            values = "".join(f'<c r="{col}{row}" t="inlineStr"><is><t>{col}{row}</t></is></c>' for col in "ABCD")
            rows += f'<row r="{row}">{values}</row>'
        if dynamic:
            rows = rows.replace('<c r="A1" t="inlineStr"><is><t>A1</t></is></c>', '<c r="A1"><v>1</v></c>')
        merges = ('<rowBreaks count="1" manualBreakCount="1"><brk id="3" min="0" max="16383" man="1"/></rowBreaks>'
                  '<colBreaks count="1" manualBreakCount="1"><brk id="3" min="0" max="1048575" man="1"/></colBreaks>')
    if sys.argv[2] in ("merged", "paste", "covered"):
        rows = ('<row r="1"><c r="A1"><v>7</v></c><c r="C1"><v>9</v></c>'
                '<c r="G1"><f>A1*3</f><v>21</v></c></row>')
        merges = '<mergeCells count="2"><mergeCell ref="A1:B2"/><mergeCell ref="C1:D2"/></mergeCells>'
    if sys.argv[2] == "covered":
        rows = ('<row r="1"><c r="A1"><v>7</v></c><c r="B1"><v>100</v></c>'
                '<c r="C1"><v>9</v></c><c r="D1"><v>500</v></c></row>'
                '<row r="2"><c r="A2"><f>3+4</f><v>7</v></c></row>')
    if sys.argv[2] in ("heights", "heights-heading", "layout", "resize"):
        rows = ('<row r="1" ht="30" customHeight="1"><c r="A1"><v>5</v></c></row>'
                '<row r="2" ht="21" customHeight="1"><c r="A2"><v>6</v></c></row>'
                '<row r="3"><c r="A3"><f>A1+A2</f><v>11</v></c></row>')
    if sys.argv[2] in ("layout", "resize"):
        rows = rows.replace('r="A3"', 'r="C3"')
    cols = ""
    if sys.argv[2] in ("widths", "widths-heading", "layout", "resize"):
        cols = ('<cols><col min="1" max="1" width="21" customWidth="1"/>'
                '<col min="2" max="2" width="9" customWidth="1"/></cols>')
    if sys.argv[2] in ("heights", "heights-heading", "widths", "widths-heading", "layout", "resize"):
        rows += '<row r="5"><c r="E5" t="inlineStr"><is><t>END</t></is></c></row>'
    z.writestr('xl/worksheets/sheet1.xml', f'<worksheet xmlns="{s}">{cols}<sheetData>{rows}</sheetData>{merges}</worksheet>')
PY
if [[ $kind == resize ]]; then
    mkdir -p "$XDG_STATE_HOME/wxele"
    printf false > "$XDG_STATE_HOME/wxele/sheet-home-single-row"
fi
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1440 900
sleep 1
if [[ $kind == resize ]]; then
    layout=${3:-"$scratch/resize"}
    mkdir "$layout"
    cp "$book" "$layout/source.xlsx"
    # Finish both gestures within the typing coalescing interval.
    xdotool mousemove --window "$window" 190 201 sleep .1 mousedown 1 sleep .05 \
        mousemove --window "$window" 218 201 sleep .08 mouseup 1 sleep .12 \
        mousemove --window "$window" 25 253 sleep .06 mousedown 1 sleep .05 \
        mousemove --window "$window" 25 277 sleep .08 mouseup 1
    sleep .6
    for stage in both width original redo-width redo-both; do
        case "$stage" in
            width|original) xdotool key ctrl+z sleep .5 ;;
            redo-*) xdotool key ctrl+y sleep .5 ;;
        esac
        xdotool key ctrl+s sleep .8
        cp "$book" "$layout/$stage.xlsx"
    done
    fonts=()
    if [[ -n ${3:-} ]]; then fonts=(--portable-fonts); fi
    for stage in source both width original redo-width redo-both; do
        "$1" "${fonts[@]}" --export-print "$layout/$stage.xlsx" "$layout/$stage.pdf"
    done
    python3 -B scripts/compare-resize-history.py "$layout"
    exit 0
fi
if [[ $kind == layout || $kind == widths || $kind == widths-heading || $kind == heights || $kind == heights-heading ]]; then
    xdotool windowsize --sync "$window" 1460 940
    sleep .5
    layout=${3:-"$scratch/layout"}
    mkdir "$layout"
    cp "$book" "$layout/source.xlsx"
    direction=Right item=12 x=310 y=201
    if [[ $kind == heights* ]]; then
        direction=Down item=13 x=28 y=294
    fi
    if [[ $kind == layout ]]; then
        item=14
        xdotool key --delay 170 ctrl+Home ctrl+b shift+Right shift+Down ctrl+c
    else
        xdotool key --delay 140 ctrl+Home "shift+$direction" ctrl+c
    fi
    sleep .4
    if [[ $kind == *-heading ]]; then
        xdotool mousemove --window "$window" "$x" "$y" sleep .25 click 3
        sleep .45
        xdotool key End
    else
        if [[ $kind == layout ]]; then
            xdotool key --delay 140 ctrl+Home Right Right Down Down shift+F10
        else
            xdotool key --delay 140 ctrl+Home "$direction" "$direction" shift+F10
        fi
        sleep .4
        xdotool key --delay 95 --repeat "$item" Down
    fi
    sleep .25
    xdotool key Return
    sleep .5
    xdotool key ctrl+s
    sleep 1
    cp "$book" "$layout/linux.xlsx"
    if [[ $kind == layout ]]; then
        xdotool key ctrl+z sleep .6 key ctrl+s sleep 1
        cp "$book" "$layout/undo.xlsx"
        xdotool key ctrl+y sleep .6 key ctrl+s sleep 1
        cp "$book" "$layout/redo.xlsx"
    fi
    fonts=()
    if [[ -n ${3:-} ]]; then fonts=(--portable-fonts); fi
    stages=(source linux)
    if [[ $kind == layout ]]; then stages+=(undo redo); fi
    for stage in "${stages[@]}"; do
        "$1" "${fonts[@]}" --export-print "$layout/$stage.xlsx" "$layout/$stage.pdf"
    done
    python3 -B - "$layout" "$kind" <<'PY'
import runpy, sys
from pathlib import Path
checks = runpy.run_path("scripts/compare-pasted-dimensions.py")
checks["check_edit"](Path(sys.argv[1]) / "linux.xlsx", sys.argv[2])
if sys.argv[2] == "layout":
    checks["check_edit"](Path(sys.argv[1]) / "undo.xlsx", "layout-undo")
    checks["check_edit"](Path(sys.argv[1]) / "redo.xlsx", "layout")
dx, dy, _ = checks["check_displacement"](Path(sys.argv[1]), sys.argv[2])
print(f"E5 moved right {dx:.2f} pt, down {dy:.2f} pt")
PY
    exit 0
fi
if [[ $kind == implicit || $kind == freeze || $kind == freeze-print || $kind == freeze-dynamic ]]; then
    fonts=()
    if [[ -n ${3:-} ]]; then fonts=(--portable-fonts); fi
    if [[ $kind == implicit && -z ${3:-} ]]; then
        set -- "$1" "$kind" "$scratch/layout"
    fi
    if [[ -n ${3:-} ]]; then
        mkdir "$3"
        cp "$book" "$3/source.xlsx"
    fi
    xdotool windowsize --sync "$window" 1460 940
    sleep .5
    freeze_item() {
        xdotool mousemove --window "$window" "$1" "$2" click 3
        sleep .45
        xdotool mousemove --window "$window" "$(($1 + 65))" "$(($2 + 21 + 34 * $3))" sleep .2 click 1
        sleep .5
    }
    if [[ $kind == freeze-print || $kind == freeze-dynamic ]]; then
        freeze_item 28 252 6
        freeze_item 165 201 7
        freeze_item 28 252 8
        freeze_item 165 201 9
        # Remove both on-screen splits. The repeated print bands must remain.
        freeze_item 28 252 7
        freeze_item 165 201 8
        if [[ $kind == freeze-dynamic ]]; then
            # Both source formulas would now move their bands by one.
            xdotool key ctrl+Home
            sleep .3
            xdotool key 2 Return
            sleep .4
        fi
        xdotool key ctrl+s
        sleep 1
        "$1" --inspect "$book" >"$scratch/frozen.json"
        "$1" --export-print "$book" "$scratch/bands.pdf"
        python3 -B - "$scratch" "$kind" <<'PY'
import json,runpy,sys,zipfile
import xml.etree.ElementTree as ET
from pathlib import Path
folder=Path(sys.argv[1])
sheet=json.loads((folder/"frozen.json").read_text())["content"]["Sheets"][0]
assert not any(sheet.get("frozen_panes") or [])
assert sheet["print"]["repeat_rows"]=="1:2", sheet["print"]
assert sheet["print"]["repeat_columns"]=="A:B", sheet["print"]
pages=runpy.run_path("scripts/compare-business-prints.py")["print_pages"](folder/"bands.pdf")
actual=["".join(op for op in page if isinstance(op,str)) for page in pages]
expected=["".join(f"{c}{r}" for r in rows for c in cols)
          for rows in ("123","124") for cols in ("ABC","ABD")]
if sys.argv[2] == "freeze-dynamic":
    with zipfile.ZipFile(folder/"move.xlsx") as book:
        names=ET.fromstring(book.read("xl/workbook.xml"))
    titles=names.find("./{*}definedNames/{*}definedName[@name='_xlnm.Print_Titles']")
    assert titles is not None
    assert titles.text=="'帳票'!$1:$2,'帳票'!$A:$B", titles.text
    expected=[page.replace("A1","2") for page in expected]
print("Repeated headings",actual)
assert sorted(actual)==sorted(expected), expected
PY
        if [[ -n ${3:-} ]]; then
            cp "$book" "$3/linux.xlsx"
            cp "$scratch/bands.pdf" "$3/linux.pdf"
        fi
        exit 0
    fi
    verify_split() {
        xdotool key ctrl+s
        sleep .9
        "$1" --inspect "$book" >"$scratch/frozen.json"
        python3 - "$scratch/frozen.json" "$2" "$3" <<'PY'
import sys,json
sheet=json.load(open(sys.argv[1]))["content"]["Sheets"][0]
print("Frozen",sheet.get("frozen_panes"),"origin",sheet.get("view_origin"))
assert (sheet.get("frozen_panes") or [0,0]) == list(map(int,sys.argv[2:]))
assert sheet["cells"]["C1"]["value"]=="22"
PY
    }
    freeze_item 28 252 6
    verify_split "$1" 2 0
    freeze_item 165 201 7
    verify_split "$1" 2 2
    if [[ -n ${3:-} ]]; then cp "$book" "$3/linux.xlsx"; fi
    if [[ $kind == implicit ]]; then
        for stage in source linux; do
            "$1" "${fonts[@]}" --export-print "$3/$stage.xlsx" "$3/$stage.pdf"
        done
        python3 -B scripts/compare-implicit-styles.py "$3"
        exit 0
    fi
    read_address() {
        printf pending | xclip -selection clipboard
        xdotool mousemove --window "$window" 62 167 click 1 sleep .3 key --delay 130 ctrl+a ctrl+c
        sleep .4
        address=$(timeout 4 xclip -selection clipboard -o)
        echo "Address: $address"
        xdotool key Escape
        sleep .3
    }
    # Drag the unfrozen body in both directions, then hit the fixed corner.
    xdotool mousemove --window "$window" 214 268 mousedown 1 sleep .2
    xdotool mousemove --window "$window" 600 500 sleep .2
    xdotool mousemove --window "$window" 1455 931 sleep 3 mouseup 1 sleep .6
    read_address
    [[ $address =~ ^C3:[A-Z]{2,}[0-9]{2,}$ ]]
    xdotool mousemove --window "$window" 165 252 click 1 sleep .4
    read_address
    [[ $address == B2 ]]
    freeze_item 28 252 7
    verify_split "$1" 0 2
    xdotool key ctrl+z
    sleep .4
    verify_split "$1" 2 2
    freeze_item 165 201 8
    verify_split "$1" 2 0
    exit 0
fi
if [[ $kind == covered ]]; then
    source scripts/linux-save-check.sh
    xdotool mousemove --window "$window" 88 163 sleep .25 mousedown 1 sleep .2 \
        mousemove --window "$window" 247 181 sleep .35 mouseup 1 sleep .6
    xdotool mousemove --window "$window" 854 891 click 1 sleep .4
    total=$(timeout 3 xclip -selection clipboard -o)
    echo "Visible selection total: $total"
    test "$total" = 16
    xdotool key Delete sleep .6
    save_changed_workbook "$book"
    "$1" --inspect "$book" >"$scratch/cleared.json"
    xdotool key ctrl+z sleep .6
    save_changed_workbook "$book"
    "$1" --inspect "$book" >"$scratch/restored.json"
    python3 - "$scratch" <<'PY'
import json, pathlib, sys
for name in ("cleared", "restored"):
    sheet = json.loads((pathlib.Path(sys.argv[1]) / (name + ".json")).read_text())["content"]["Sheets"][0]
    assert sorted(sheet["merges"]) == ["A1:B2", "C1:D2"]
    inputs = {addr: cell["input"] for addr, cell in sheet["cells"].items() if cell["input"]}
    expected = {"B1":"100", "D1":"500", "A2":"=3+4"}
    if name == "restored":
        expected.update(A1="7", C1="9")
    assert inputs == expected, (name, inputs)
    print(name, inputs)
PY
    exit 0
fi
if [[ $kind == paste ]]; then
    source scripts/linux-save-check.sh
    # Two incoming values cannot share C1:D2. Neither may be committed.
    xdotool mousemove --window "$window" 203 165 sleep .2 click 1
    printf '31\t47' | xclip -selection clipboard -in
    sleep .4
    xdotool key ctrl+shift+v sleep .7
    # A single value anywhere inside A1:B2 belongs to the top-left cell.
    xdotool mousemove --window "$window" 137 184 sleep .2 click 1
    printf '11' | xclip -selection clipboard -in
    sleep .4
    xdotool key ctrl+shift+v sleep .7 key ctrl+z sleep .4 key ctrl+y sleep .4
    save_changed_workbook "$book"
    python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    root = ET.fromstring(z.read("xl/worksheets/sheet1.xml"))
refs = [m.get("ref") for m in root.findall(".//{*}mergeCell")]
values = {c.get("r"): c.findtext("{*}v") for c in root.findall(".//{*}c") if c.find("{*}v") is not None}
print("Merged paste", refs, values)
assert refs == ["A1:B2", "C1:D2"]
assert values == {"A1": "11", "C1": "9", "G1": "33"}
assert root.findtext(".//{*}c[@r='G1']/{*}f") == "A1*3"
PY
    exit 0
fi
if [[ $kind == merged ]]; then
    xdotool mousemove --window "$window" 80 165 sleep .2 click 1
else
    xdotool key --delay 180 ctrl+Home shift+Right shift+Down
fi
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
drag() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool mousedown 1
    sleep 0.2
    xdotool mousemove --window "$window" "$3" "$4"
    sleep 0.4
    if [[ ${5:-} == cancel ]]; then
        xdotool key Escape
        sleep 0.3
    fi
    xdotool mouseup 1
    sleep 0.5
}
save() {
    xdotool key ctrl+s
    sleep 1
    "$1" --inspect "$book" > "$scratch/$2.json"
}
# Grab inside the right edge above the handle. Default columns are 64 px.
x=$((hx-1))
y=$((hy-12))
echo "Frame $x $y"
if [[ $kind == edge ]]; then
    # Drop inside the grid after scrolling. Outside releases deliberately cancel.
    xdotool mousemove --window "$window" "$x" "$y" sleep .3 mousedown 1 sleep .2
    xdotool mousemove --window "$window" "$x" 890 sleep 4
    xdotool mousemove --window "$window" "$x" 790 sleep .3 mouseup 1 sleep .6
    save "$1" moved
    xdotool key ctrl+z
    sleep .6
    save "$1" undone
    python3 - "$scratch" <<'PY'
import json,sys
from pathlib import Path
def cells(name):
    return json.loads((Path(sys.argv[1])/(name+".json")).read_text())["content"]["Sheets"][0]["cells"]
moved = cells("moved")
row, = [int(key[1:]) for key,c in moved.items() if key.startswith("A") and c["input"]=="7"]
print("Moved to row",row)
assert row>90 and not moved.get("A1",{}).get("input")
assert moved[f"A{row+1}"]["input"]=="商品"
assert moved[f"B{row}"]["input"]==f"=A{row}*3"
assert moved["C1"]["input"]==f"=B{row}+1" and moved["C1"]["value"]=="22"
original = cells("undone")
assert original["A1"]["input"]=="7" and original["A2"]["input"]=="商品"
assert original["B1"]["input"]=="=A1*3" and original["C1"]["input"]=="=B1+1"
assert not original.get(f"A{row}",{}).get("input")
PY
    exit 0
fi
# Find the red confirmation button without relying on a given font width.
overwrite_button() {
    python3 - "$window" <<'PY'
import ctypes as c, sys
x=c.CDLL('libX11.so.6')
x.XOpenDisplay.restype=x.XGetImage.restype=c.c_void_p
d=c.c_void_p(x.XOpenDisplay(None))
im=c.c_void_p(x.XGetImage(d,int(sys.argv[1]),0,0,300,280,-1,2))
assert im.value
def red(pixel):
    r,g,b=(pixel>>16)&255,(pixel>>8)&255,pixel&255
    return r>140 and r>g+55 and r>b+45
rows=[(j,[i for i in range(300) if red(x.XGetPixel(im,i,j))]) for j in range(280)]
band=[(j,xs) for j,xs in rows if len(xs)>55]
assert len(band)>5, 'overwrite confirmation not visible'
xs=max((xs for j,xs in band),key=len)
print((min(xs)+max(xs))//2,(band[0][0]+band[-1][0])//2)
PY
}
# C1 contains a value or a dependent formula. Escape must leave the selection intact.
drag "$x" "$y" "$((x+96))" "$y"
overwrite_button
xdotool key Escape
sleep .3
save "$1" occupied
for mode in replace_copy replace_move; do
    if [[ $mode == replace_copy ]]; then xdotool keydown ctrl; sleep .3; fi
    drag "$x" "$y" "$((x+96))" "$y"
    xdotool keyup ctrl
    read -r bx by < <(overwrite_button)
    xdotool mousemove --window "$window" "$bx" "$by" sleep .2 click 1
    sleep .5
    save "$1" "$mode"
    xdotool key ctrl+z
    sleep .5
    save "$1" "undo_$mode"
done
if [[ $kind == merged ]]; then
    # D1:E2 cuts through C1:D2 and must leave both merges intact.
    drag "$x" "$y" "$((x+160))" "$y"
    save "$1" partial
    python3 - "$scratch" <<'PY'
import json,sys,pathlib
def verify(mode, a, c, formula, areas):
    sheet=json.loads((pathlib.Path(sys.argv[1])/(mode+'.json')).read_text())['content']['Sheets'][0]
    cells={k:v['input'] for k,v in sheet['cells'].items() if v['input']}
    print(mode, cells, sheet['merges'])
    assert sorted(sheet['merges']) == areas
    assert cells == ({'A1':a} if a else {}) | {'C1':c, 'G1':formula}
    assert sheet['cells']['G1']['value'] == '21'
both=['A1:B2','C1:D2']
for name in ('occupied', 'partial', 'undo_replace_copy', 'undo_replace_move'):
    verify(name, '7','9','=A1*3',both)
verify('replace_copy', '7','7','=A1*3',both)
verify('replace_move', None,'7','=C1*3',['C1:D2'])
PY
    exit 0
fi
drag "$x" "$y" "$((x+160))" "$y" cancel
save "$1" cancelled
# A three-pixel wobble over the bottom stroke must not shift the range down.
drag "$((x-30))" "$((hy-1))" "$((x+162))" "$((hy+2))"
save "$1" moved
xdotool keydown ctrl
sleep 0.3
drag "$((x+192))" "$y" "$((x+165))" "$((y+60))"
xdotool keyup ctrl
save "$1" copied
xdotool key ctrl+z
sleep 0.5
save "$1" undone
xdotool key ctrl+z
sleep 0.5
save "$1" restored
python3 - "$scratch" <<'PY'
import json,sys,pathlib
def cells(mode):
    sheet=json.loads((pathlib.Path(sys.argv[1])/(mode+'.json')).read_text())['content']['Sheets'][0]
    data={k:v['input'] for k,v in sheet['cells'].items() if v['input']}
    print(mode,data)
    return data
original=cells('occupied')
assert cells('undo_replace_move') == cells('undo_replace_copy') == original
replacement={'C1':'7','D1':'=C1*3','C2':'商品'}
assert cells('replace_move') == replacement
assert cells('replace_copy') == {**original, **replacement}
moved=cells('moved')
copied=cells('copied')
assert cells('undone') == moved
assert cells('occupied') == cells('cancelled') == cells('restored') == {'A1':'7','B1':'=A1*3','C1':'=B1+1','A2':'商品'}
assert moved == {'D1':'7','E1':'=D1*3','C1':'=E1+1','D2':'商品'}
assert copied == dict(moved,D4='7',E4='=D4*3',D5='商品')
PY
ISOLATED
