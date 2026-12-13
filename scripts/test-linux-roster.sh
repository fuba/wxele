#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.xlsx"; exit 0 ;;
        --filename=*.tsv) echo "$TABLE_TEST_OUTPUT/table.tsv"; exit 0 ;;
        --filename=*.csv) echo "$TABLE_TEST_OUTPUT/table.csv"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
printf "氏名,よみ,住所\n山田,やまだ,서울\n佐藤,さとう,Việt🦀\n青木,あおき,上海\n" >"$scratch/input.csv"
cp "$scratch/input.csv" "$scratch/original"
"$binary" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.5
}
xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right; sleep 0.6
click 1324 182
xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right shift+Right
sleep 0.5
click 236 71
click 236 92
click 152 63
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf '%s\n' "$actual"
test "$actual" = $'氏名\tよみ\t住所\n青木\tあおき\t上海\n佐藤\tさとう\tViệt🦀\n山田\tやまだ\t서울'
xdotool key ctrl+s
sleep 1
cmp "$scratch/input.csv" "$scratch/original"
python3 - "$scratch/book.xlsx" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read(next(n for n in book.namelist() if n.startswith('xl/worksheets/') and n.endswith('.xml'))))
    shared = []
    if 'xl/sharedStrings.xml' in book.namelist():
        shared = list(ET.fromstring(book.read('xl/sharedStrings.xml')))
    for index, reading in enumerate([None, 'あおき', 'さとう', 'やまだ'], 1):
        c = sheet.find(f".//{{*}}c[@r='A{index}']")
        value = shared[int(c.findtext('{*}v'))] if c.get('t') == 's' else c
        assert value.findtext('.//{*}rPh/{*}t') == reading
PY
"$binary" --export-print "$scratch/book.xlsx" "$scratch/book.pdf" | grep '^1 pages,'
ISOLATED
