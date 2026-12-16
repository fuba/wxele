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
for file in "$book" "$out/notice.pdf" "$out/page2.png"; do
    test ! -e "$file" && test ! -L "$file" || exit 1
done
cp examples/案内状.docx "$book"
"$1" --open "$book" --ribbon ホーム &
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
# Replace a reverse selection away from the document start. Undo must
# restore the selection, and redo must leave the caret after the new text.
key ctrl+Home
key Down
key End
key shift+Home
printf '営業部の皆様😀' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
sleep .2
key ctrl+v
key ctrl+z
key ctrl+c
timeout 3 xclip -selection clipboard -o | grep -Fx 'お取引先各位'
key ctrl+y
key shift+Home
key ctrl+c
timeout 3 xclip -selection clipboard -o | grep -Fx '営業部の皆様😀'
key ctrl+z
key ctrl+Home
key shift+End
key ctrl+b
key ctrl+i
key ctrl+u
key ctrl+e
key ctrl+Home
key Down
key ctrl+r
key ctrl+5
key Down
key ctrl+l
key ctrl+2
key Down
key ctrl+j
key ctrl+1
key ctrl+End
key ctrl+Return
printf '別紙　当日のプログラム' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
sleep 0.2
key ctrl+v
key shift+Return
printf "午前10時　受付開始" | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
sleep 0.2
key ctrl+v
key ctrl+e
key ctrl+s
sleep 1
"$1" --inspect "$book" >"$scratch/inspect.json"
"$1" --export-print "$book" "$out/notice.pdf" | grep '^2 pages,'
"$1" --render "$book" "$out/page2.png" --print-layout --page 2
python3 - "$book" <<'CHECK'
from xml.etree import ElementTree as ET
from zipfile import ZipFile
import sys
w = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
with ZipFile(sys.argv[1]) as doc:
    root = ET.fromstring(doc.read("word/document.xml"))
body = root.find(w+"body")
first = body.find(w+"p")
for paragraph, expected in zip(body.findall(w+"p")[1:4], ("right","left","both")):
    jc = paragraph.find(w+"pPr/"+w+"jc")
    actual = "left" if jc is None else jc.get(w+"val")
    assert actual == expected, (actual, expected)
for p, expected in zip(body.findall(w+"p")[1:4], ("360","480","240")):
    spacing = p.find(w+"pPr/"+w+"spacing")
    assert spacing is not None and spacing.get(w+"line") == expected, ET.tostring(p)
    assert spacing.get(w+"lineRule","auto") == "auto"
assert first.find(w+"pPr/"+w+"jc").get(w+"val") == "center"
run = next(r for r in first.iter(w+"r") if "2027" in "".join(r.itertext()))
for prop in ["b","i","u"]:
    value = run.find(w+"rPr/"+w+prop)
    assert value is not None and value.get(w+"val") not in ("none","0","false"), prop
assert any(br.get(w+"type") == "page" for br in body.iter(w+"br"))
last = body.findall(w+"p")[-1]
assert last.find(w+"pPr/"+w+"jc").get(w+"val") == "center"
assert any(br.get(w+"type", "textWrapping") == "textWrapping" for br in last.iter(w+"br"))
assert "別紙　当日のプログラム午前10時　受付開始" in "".join(last.itertext())
assert "別紙　当日のプログラム" in "".join(body.itertext())
assert "あおばかいかん" in "".join(body.itertext())
print("Formatting, alignment, line spacing, ruby, soft break, page break and pasted text verified.")
CHECK
ISOLATED
