#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
out=${2:-$scratch}
mkdir -p "$out"
book="$out/notice.docx"
for file in "$book" "$out/notice.pdf"; do
    test ! -e "$file" && test ! -L "$file" || exit 1
done
cp examples/案内状.docx "$book"
"$1" --open "$book" --ribbon 段落の書式 &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
xdotool mousemove --window "$window" 700 350 click 1
sleep 0.3
key() {
    xdotool key --delay 90 "$1"
    sleep 0.3
}
key ctrl+Home
for i in {1..4}; do key Down; done
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.4
}
click 460 68
click 456 132
click 700 350
key ctrl+Home
for i in {1..4}; do key Down; done
key End
key Return
printf '追加の本文です。' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
sleep 0.2
key ctrl+v
source scripts/linux-save-check.sh
save_changed_workbook "$book"
"$1" --export-print "$book" "$out/notice.pdf"
python3 - "$book" "$out/notice.pdf" <<'CHECK'
from zipfile import ZipFile
import sys
import xml.etree.ElementTree as ET

def paragraphs(package):
    return ET.fromstring(package.read('word/document.xml')).findall('./{*}body/{*}p')

w = '{http://schemas.openxmlformats.org/wordprocessingml/2006/main}'
with ZipFile(sys.argv[1]) as saved, ZipFile('examples/案内状.docx') as original:
    ps = paragraphs(saved)
    expected = [''.join(p.itertext()) for p in paragraphs(original)]
    expected.insert(5, '追加の本文です。')
    assert [''.join(p.itertext()) for p in ps] == expected
    assert ps[5].find('./{*}pPr/{*}pStyle').get(w+'val') == 'Normal'
    assert ps[4].find('./{*}pPr/{*}pStyle').get(w+'val') == 'Heading1'
    rels = ET.fromstring(saved.read('word/_rels/document.xml.rels'))
    assert len([r for r in rels if r.get('Type').endswith('/styles')]) == 1
    styles = ET.fromstring(saved.read('word/styles.xml'))
    assert {s.get(w+'styleId') for s in styles} == {'Normal','Heading1','Heading2','Heading3'}
    title = ''.join(ps[4].itertext())
with open(sys.argv[2], 'rb') as pdf:
    data = pdf.read()
    def bookmark(text):
        return b'/Title <FEFF' + text.encode('utf-16-be').hex().upper().encode() + b'>'
    assert bookmark(title) in data
    assert bookmark(expected[5]) not in data
CHECK
ISOLATED
