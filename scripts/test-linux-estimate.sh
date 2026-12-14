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
for ext in xlsx pdf png; do test ! -e "$OUT/見積書.$ext"; done
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$OUT/見積書.xlsx"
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
xdotool mousemove --window "$window" 244 85
sleep 0.3
xdotool click 1
sleep 1
xdotool getwindowname "$window" | grep 見積書
xdotool key ctrl+s
for attempt in {1..40}; do
    test ! -s "$OUT/見積書.xlsx" || break
    sleep 0.1
done
"$1" --inspect "$OUT/見積書.xlsx" >"$scratch/book.json"
grep -Fq '"value": "143000"' "$scratch/book.json"
"$1" --render "$OUT/見積書.xlsx" "$OUT/見積書.png" --print-layout
"$1" --export-print "$OUT/見積書.xlsx" "$OUT/見積書.pdf" | grep '^1 pages,'
# Reopen a copy so the template output remains available for comparison.
kill "$app"
wait "$app" || true
source scripts/linux-save-check.sh
book="$scratch/repriced.xlsx"
cp "$OUT/見積書.xlsx" "$book"
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
edit() {
    xdotool mousemove --window "$window" 63 167
    sleep 0.25
    xdotool click 1
    sleep 0.25
    xdotool key ctrl+a
    xdotool type --delay 100 "$1"
    xdotool key Return
    sleep 0.5
    xdotool key --delay 150 ctrl+c
    sleep 0.35
    current=$(timeout 3 xclip -selection clipboard -o)
    printf '%s: %s -> %s\n' "$1" "$current" "$3"
    test "$current" = "$2"
    xdotool type --delay 160 "$3"
    xdotool key Return
    sleep 0.5
}
edit C14 4 6
edit E14 15,000 12000
save_changed_workbook "$book"
python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
    styles = ET.fromstring(z.read("xl/styles.xml"))
    cells = {c.get("r"): c for c in sheet.findall(".//{*}c")}
    for ref, value in {"C14":6, "E14":12000, "F14":72000, "F23":142000,
                       "F24":14200, "F25":156200, "C9":156200}.items():
        actual = cells[ref].findtext("{*}v")
        assert actual == str(value), (ref, actual, value)
    assert sheet.find(".//{*}mergeCell[@ref='C9:F9']") is not None
    style = styles.find("{*}cellXfs")[int(cells["F14"].get("s"))]
    border = styles.find("{*}borders")[int(style.get("borderId"))]
    assert border.find("{*}bottom").get("style") == "thin"
    assert sheet.find("{*}pageSetup").get("paperSize") == "9"
    print("Repriced estimate: 156200, A4, merged title and line borders verified")
PY
"$1" --export-print "$book" "$scratch/repriced.pdf" | grep '^1 pages,'
ISOLATED
