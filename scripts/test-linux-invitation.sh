#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export OUT="${2:-$scratch}" PATH="$scratch:$PATH"
mkdir -p "$OUT"
OUT=$(realpath "$OUT")
for ext in docx pdf png doc doc.pdf doc.png; do test ! -e "$OUT/案内状.$ext"; done
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
if test -e "$OUT/案内状.docx"; then echo "$OUT/案内状.doc"; else echo "$OUT/案内状.docx"; fi
PICKER
chmod +x "$scratch/zenity"
cp examples/売上集計.xlsx "$scratch/source.xlsx"
"$1" --open "$scratch/source.xlsx" --ribbon ファイル &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
xdotool mousemove --window "$window" 310 85
sleep 0.3
xdotool click 1
sleep 1
xdotool getwindowname "$window" | grep 案内状
xdotool mousemove --window "$window" 700 350 click 1
sleep 0.3
xdotool key --delay 150 ctrl+Home shift+End
sleep 0.3
printf "2027年1月18日" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
sleep 0.2
xdotool key ctrl+v
sleep 0.6
xdotool key ctrl+s
for attempt in {1..40}; do
    test ! -s "$OUT/案内状.docx" || break
    sleep 0.1
done
"$1" --inspect "$OUT/案内状.docx" >"$scratch/book.json"
"$1" --render "$OUT/案内状.docx" "$OUT/案内状.png" --print-layout
"$1" --export-print "$OUT/案内状.docx" "$OUT/案内状.pdf" | grep '^1 pages,'
xdotool key ctrl+shift+s
sleep 1
"$1" --inspect "$OUT/案内状.doc" >"$scratch/old.json"
"$1" --render "$OUT/案内状.doc" "$OUT/案内状.doc.png" --print-layout
"$1" --export-print "$OUT/案内状.doc" "$OUT/案内状.doc.pdf" | grep '^1 pages,'
python3 - "$OUT" "$scratch" <<'CHECK'
from pathlib import Path
from zipfile import ZipFile
import json, sys
out, temp = map(Path,sys.argv[1:])
with ZipFile(out/'案内状.docx') as book:
    xml = book.read('word/document.xml').decode()
    assert 'あおばかいかん' in xml and 'rubyBase' in xml
    assert "sans-serif" not in xml
assert 'あおばかいかん'.encode('utf-16-le') in (out/'案内状.doc').read_bytes()
def lines(name):
    return json.loads((temp/name).read_text())['content']['Text']
a,b=lines('book.json'),lines('old.json')
assert [p['text'] for p in a] == [p['text'] for p in b]
assert len(a)==15
assert a[0]["text"] == "2027年1月18日", a[0]["text"]
for i in range(len(a)):
    assert a[i]['format']['alignment']==b[i]['format']['alignment']
print("DOCX and DOC retain the same 15 paragraphs and alignments.")
CHECK
cmp "$OUT/案内状.png" "$OUT/案内状.doc.png"
ISOLATED
