#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
book="$scratch/lists.docx"
python3 - "$book" <<'PY'
import sys, zipfile
w = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main'
r = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'
rels = 'http://schemas.openxmlformats.org/package/2006/relationships'
with zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as z:
    types = ''.join(f'<Override PartName="/word/{path}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>' for path, kind in [('document','document.main'),('lists','numbering'),('styles','styles')])
    z.writestr('[Content_Types].xml', f'<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{types}</Types>')
    z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="doc" Type="{r}/officeDocument" Target="word/document.xml"/></Relationships>')
    z.writestr('word/_rels/document.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="ls" Type="{r}/numbering" Target="lists.xml"/><Relationship Id="st" Type="{r}/styles" Target="styles.xml"/></Relationships>')
    z.writestr('word/styles.xml', f'<w:styles xmlns:w="{w}"><w:style w:type="paragraph" w:styleId="Dot"><w:name w:val="Dot"/><w:pPr><w:numPr><w:numId w:val="5"/></w:numPr></w:pPr></w:style></w:styles>')
    levels = ''.join(f'<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{pattern}"/><w:pPr><w:ind w:left="{720*(i+1)}" w:hanging="600"/></w:pPr></w:lvl>' for i,fmt,pattern in [(0,'decimal','%1.'),(1,'lowerLetter','%1.%2)'),(2,'japaneseCounting','第%3項')])
    z.writestr('word/lists.xml', f'<w:numbering xmlns:w="{w}"><w:abstractNum w:abstractNumId="0">{levels}</w:abstractNum><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl></w:abstractNum><w:num w:numId="4"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="3"/></w:lvlOverride></w:num><w:num w:numId="5"><w:abstractNumId w:val="1"/></w:num></w:numbering>')
    body = ''
    for i, text in [(0,'Overview'),(1,'Plan'),(1,'Report'),(2,'資料'),(-1,'Note'),(0,'Next'),(1,'Again')]:
        props = '<w:pStyle w:val="Dot"/>' if i < 0 else f'<w:numPr><w:ilvl w:val="{i}"/><w:numId w:val="4"/></w:numPr>'
        if text == 'Next':
            props = '<w:pageBreakBefore/>' + props
        body += f'<w:p><w:pPr>{props}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>'
    z.writestr('word/document.xml', f'<w:document xmlns:w="{w}"><w:body>{body}<w:sectPr/></w:body></w:document>')
PY
"$1" --export-print "$book" "$scratch/before.pdf"
"$1" --open "$book" --ribbon 段落の書式 &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
# This fixture keeps a three-character Japanese marker on an untouched
# paragraph. The gutter stays the same width throughout the edits.
check_labels() {
echo "Checking visible list markers: $1"
python3 - "$window" "$1" <<'PY'
import ctypes as c, sys
x = c.CDLL("libX11.so.6")
x.XOpenDisplay.restype = x.XGetImage.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
sample = c.c_void_p(x.XGetImage(display, int(sys.argv[1]), 0, 150, 64, 200, -1, 2))
assert sample.value
for row, expected in enumerate(sys.argv[2]):
    top = round(2 + row * 20.8)
    ink = [i for j in range(top, top+20) for i in range(5,63)
           if (x.XGetPixel(sample,i,j) & 255) < 140]
    actual = '-' if not ink else 'J' if min(ink) < 25 else 'L' if min(ink) < 42 else 'N'
    assert actual == expected, (row, expected, actual, min(ink,default=None))
PY
}
check_labels NLLJNNL
xdotool mousemove --window "$window" 700 350 click 1
sleep 0.4
xdotool key --delay 180 ctrl+a ctrl+c
sleep 0.4
copied=$(timeout 3 xclip -selection clipboard -o | tr -d '\r')
[[ "$copied" == $'Overview\nPlan\nReport\n資料\nNote\nNext\nAgain' ]] || { printf '%q\n' "$copied"; exit 1; }
xdotool key --delay 180 ctrl+Home End
xdotool type --delay 120 'X'
sleep 0.5
xdotool key ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/after.pdf"
cp "$book" "$scratch/edited.docx"
xdotool key --delay 180 ctrl+Home End Return
sleep 0.5
xdotool type --delay 100 'Added'
sleep 0.4
xdotool key ctrl+s
sleep 1
check_labels NNLLJNNL
"$1" --export-print "$book" "$scratch/split.pdf"
# Replace the first two paragraphs only. A selection ending at the
# beginning of the third paragraph must leave its list reference intact.
xdotool key --delay 180 ctrl+Home shift+Down shift+Down
sleep 0.5
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.25
    xdotool click 1
    sleep 0.5
}
click 238 86
click 230 198
xdotool key ctrl+s
sleep 1
check_labels JJLLJNNL
"$1" --export-print "$book" "$scratch/japanese.pdf"
cp "$book" "$scratch/japanese.docx"
click 238 86
click 230 313
xdotool key ctrl+s
sleep 1
check_labels --LLJNNL
"$1" --export-print "$book" "$scratch/cleared.pdf"
python3 -B - "$scratch" <<'PY'
from pathlib import Path
import runpy,sys,zipfile,xml.etree.ElementTree as ET
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
root = Path(sys.argv[1])
for name, suffix in [('before',''),('after','X')]:
    text = ''.join(x for x in commands(root/(name+'.pdf')) if isinstance(x,str))
    print(name,text)
    assert text == '3.Overview'+suffix+'3.a)Plan3.b)Report第一項資料•Note4.Next4.a)Again', text
text = ''.join(x for x in commands(root/'split.pdf') if isinstance(x,str))
print('split', text)
assert text == '3.OverviewX4.Added4.a)Plan4.b)Report第一項資料•Note5.Next5.a)Again', text
for mode, prefix in [('japanese','第一項OverviewX第二項Added'), ('cleared','OverviewXAdded')]:
    text = ''.join(x for x in commands(root/(mode+'.pdf')) if isinstance(x,str))
    print(mode, text)
    assert text.startswith(prefix+'3.a)Plan3.b)Report第一項資料•Note'), text
with zipfile.ZipFile(root/'japanese.docx') as book:
    assert 'word/numbering.xml' not in book.namelist()
    lists = ET.fromstring(book.read('word/lists.xml'))
    assert len(lists.findall('{*}num')) == 3
    assert len(lists.findall('{*}abstractNum')) == 3
    rels = ET.fromstring(book.read('word/_rels/document.xml.rels'))
    assert [r.get('Target') for r in rels if r.get('Type').endswith('/numbering')] == ['lists.xml']
with zipfile.ZipFile(root/'edited.docx') as book:
    assert 'word/lists.xml' in book.namelist()
    doc = ET.fromstring(book.read('word/document.xml'))
    assert len(doc.findall('.//{*}numPr')) == 6
    assert ''.join(t.text or '' for t in doc.findall('.//{*}t')) == 'OverviewXPlanReport資料NoteNextAgain'
PY
# Change two selected items, then a single item. Check that neither
# keyboard navigation nor deleting a marker changes the paragraph text.
xdotool mousemove --window "$window" 700 350 click 1
xdotool key --delay 180 ctrl+Home Down Down Home shift+Down shift+Down Tab
sleep 0.5
check_labels --JJJNNL
xdotool key shift+Tab
sleep 0.5
check_labels --LLJNNL
xdotool key --delay 180 ctrl+Home Down Down Home BackSpace
sleep 0.5
check_labels --NLJNNL
xdotool key BackSpace
sleep 0.5
check_labels ---LJNNL
xdotool key --delay 300 ctrl+z ctrl+z
sleep 0.5
check_labels --LLJNNL
# Again starts at level 1. Enter adds one item, promotes it, then exits.
xdotool key --delay 250 ctrl+End Return
sleep 0.5
check_labels --LLJNNLL
xdotool key Return
sleep 0.5
check_labels --LLJNNLN
xdotool key Return
sleep 0.5
check_labels --LLJNNL-
xdotool type --delay 100 'Plain'
xdotool key ctrl+s
sleep 1
python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    ps = ET.fromstring(book.read('word/document.xml')).findall('.//{*}body/{*}p')
    text = [''.join(t.text or '' for t in p.findall('.//{*}t')) for p in ps]
    assert text == ['OverviewX','Added','Plan','Report','資料','Note','Next','Again','Plain'], text
    num = ps[-1].find('./{*}pPr/{*}numPr/{*}numId')
    assert num is None or list(num.attrib.values()) == ['0'], ET.tostring(ps[-1])
PY
# A paragraph taller than the viewport keeps a single marker, even after
# scrolling its first wrapped line offscreen and returning to the beginning.
xdotool mousemove --window "$window" 700 350 click 1
xdotool key --delay 150 ctrl+Home Down Down Home
python3 -c 'print("wrapped text " * 1200, end="")' | xclip -selection clipboard -silent 2>/dev/null
xdotool key ctrl+v
sleep 1
xdotool key ctrl+Home
sleep 0.7
check_labels --L-----
xdotool key Page_Down
sleep 0.4
xdotool click --repeat 5 --delay 100 5
sleep 0.7
check_labels --------
xdotool key ctrl+Home
sleep 0.7
check_labels --L-----
ISOLATED
