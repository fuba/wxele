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
printf '商品,品番,金額\r\n"東京,大阪",00123,240\r\nViệt🦀,12345678901234567890,300\r\n' >"$scratch/input.csv"
cp "$scratch/input.csv" "$scratch/original"
"$binary" --open "$scratch/input.csv" &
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
click 238 16
click 590 67
click 644 67
cmp "$scratch/original" "$scratch/input.csv"
printf '\357\273\277' >"$scratch/expected"
cat "$scratch/original" >>"$scratch/expected"
cmp "$scratch/expected" "$scratch/table.csv"
printf '\357\273\277商品\t品番\t金額\r\n東京,大阪\t00123\t240\r\nViệt🦀\t12345678901234567890\t300\r\n' >"$scratch/expected-tsv"
cmp "$scratch/expected-tsv" "$scratch/table.tsv"
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
grep -Fq '"display": "00123"' "$scratch/book.json"
grep -Fq '"display": "12345678901234567890"' "$scratch/book.json"
cmp "$scratch/original" "$scratch/input.csv"
echo 'Verified CSV and TSV output and subsequent XLSX save without touching the source.'
ISOLATED
