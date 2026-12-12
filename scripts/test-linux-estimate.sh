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
xdotool mousemove --window "$window" 244 63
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
ISOLATED
