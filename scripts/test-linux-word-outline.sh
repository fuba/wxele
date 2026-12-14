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
click 110 86
click 78 147
click 700 350
key ctrl+Home
for i in {1..8}; do key Down; done
click 110 86
click 78 177
# Jump back from the second heading, then type without refocusing the body.
click 775 25
click 300 80
click 225 116
printf '改訂・' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
sleep 0.2
key ctrl+v
key End
key Return
printf '開催概要は以下のとおりです。' | xclip -selection clipboard -silent 2>>"$scratch/clipboard.log"
sleep 0.2
key ctrl+v
key ctrl+s
sleep 1
"$1" --export-print "$book" "$out/notice.pdf"
python3 - "$book" "$out/notice.pdf" <<'CHECK'
from zipfile import ZipFile
import sys,re,xml.etree.ElementTree as ET
doc=ET.fromstring(ZipFile(sys.argv[1]).read("word/document.xml"))
levels = {}
for index, p in enumerate(doc.findall('./{*}body/{*}p')):
    level = p.find('./{*}pPr/{*}outlineLvl')
    if level is not None and level.get("{http://schemas.openxmlformats.org/wordprocessingml/2006/main}val") != "9":
        levels[index] = ("".join(p.itertext()), int(level.attrib["{http://schemas.openxmlformats.org/wordprocessingml/2006/main}val"]))
assert levels == {4: ("改訂・新製品発表会のご案内", 0), 9: ("記", 1)}, levels
assert "".join(doc.findall('./{*}body/{*}p')[5].itertext()) == "開催概要は以下のとおりです。"
pdf = open(sys.argv[2], "rb").read()
objects = dict(re.findall(rb"(?ms)^(\d+) 0 obj\n(.*?)\nendobj", pdf))
def bookmark(title):
    token = b"/Title <FEFF" + title.encode("utf-16-be").hex().upper().encode() + b">"
    match, = [(number, obj) for number, obj in objects.items() if token in obj]
    return match
parent, heading = bookmark(levels[4][0])
child, item = bookmark(levels[9][0])
assert b"/Parent " + parent + b" 0 R" in item
assert b"/First " + child + b" 0 R" in heading
def destination(obj):
    dest = re.search(rb"/Dest \[(\d+) 0 R /XYZ [\d.]+ ([\d.]+)", obj)
    return dest[1], float(dest[2])
page, top = destination(heading)
second_page, below = destination(item)
assert page == second_page and top > below
print("DOCX outline levels and nested PDF bookmarks verified")
CHECK
ISOLATED
