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
for ext in docx pdf; do test ! -e "$OUT/月次報告書.$ext"; done
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$OUT/月次報告書.docx"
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
xdotool mousemove --window "$window" 428 85
sleep 0.3
xdotool click 1
sleep 1
xdotool getwindowname "$window" | grep 月次報告書
xdotool mousemove --window "$window" 700 280
sleep 0.3
xdotool click 1
sleep 0.3
xdotool key ctrl+Home
sleep 0.5
xdotool key shift+End
sleep 0.3
printf "2027年2月8日" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
sleep 0.2
xdotool key ctrl+v
sleep 0.6
xdotool key ctrl+s
for attempt in {1..40}; do
    test ! -s "$OUT/月次報告書.docx" || break
    sleep 0.1
done
book="$OUT/月次報告書.docx"
"$1" --export-print "$book" "$OUT/月次報告書.pdf" | grep '^2 pages,'
python3 - "$book" "$OUT/月次報告書.pdf" <<'PY'
import runpy, sys, zipfile
import xml.etree.ElementTree as ET
from pathlib import Path

w = '{http://schemas.openxmlformats.org/wordprocessingml/2006/main}'
with zipfile.ZipFile(sys.argv[1]) as archive:
    root = ET.fromstring(archive.read('word/document.xml'))
tables = root.findall('.//' + w + 'tbl')
assert len(tables) == 2
for table, size in zip(tables, (5, 4)):
    rows = table.findall(w + 'tr')
    assert len(rows) == size and all(len(row.findall(w+'tc')) == 4 for row in rows)
    assert rows[0].find(w+'trPr/'+w+'tblHeader') is not None
assert '630' in ''.join(tables[0].itertext())
pages = []
for cmd in runpy.run_path('scripts/compare-business-prints.py')['commands'](Path(sys.argv[2])):
    if isinstance(cmd, tuple) and cmd[0] == 'page':
        pages.append('')
    if isinstance(cmd, str):
        pages[-1] += cmd
assert len(pages) == 2
assert all(s in pages[0] for s in ['2027年2月8日','月次営業報告書','法人営業','630','主な取り組み']), pages
assert all(s in pages[1] for s in ['課題と対応方針','商品ページ改訂','2月12日','承認をお願いしたい事項']), pages
print("Verified report tables, dates and page boundaries.")
PY
ISOLATED
