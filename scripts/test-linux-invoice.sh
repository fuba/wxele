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
for ext in xlsx pdf png; do test ! -e "$OUT/請求書.$ext"; done
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$OUT/請求書.xlsx"
PICKER
chmod +x "$scratch/zenity"
ext=${3:-xlsx}
cp "examples/見積書.$ext" "$scratch/source.$ext"
"$1" --open "$scratch/source.$ext" --ribbon ファイル &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
xdotool mousemove --window "$window" 368 85
sleep 0.3
xdotool click 1
sleep 1
xdotool getwindowname "$window" | grep 請求書
xdotool key ctrl+s
for attempt in {1..40}; do
    test ! -s "$OUT/請求書.xlsx" || break
    sleep 0.1
done
"$1" --inspect "$OUT/請求書.xlsx" >"$scratch/book.json"
grep -Fq '"value": "143000"' "$scratch/book.json"
grep -Fq "お支払期限　未入力" "$scratch/book.json"
grep -Fq "企画・構成" "$scratch/book.json"
cmp "examples/見積書.$ext" "$scratch/source.$ext"
"$1" --render "$OUT/請求書.xlsx" "$OUT/請求書.png" --print-layout
"$1" --export-print "$OUT/請求書.xlsx" "$OUT/請求書.pdf" | grep '^1 pages,'
grep -aFq "/MediaBox [0 0 595.28 841.89]" "$OUT/請求書.pdf"
ISOLATED
