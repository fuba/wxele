#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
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
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
printf '商品,数量,金額\n鉛筆,2,300\n手帳,3,750\n' >"$scratch/input.csv"
"$binary" --open "$scratch/input.csv" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
select_block() {
    xdotool key --delay 90 ctrl+Home Down Right Right Right shift+Right shift+Down
    sleep 0.4
}
check() {
    xdotool key ctrl+c
    sleep 0.4
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf '%s\n' "$actual"
    test "$actual" = "$1"
}
select_block
xdotool type --delay 90 'Ready'
sleep 0.3
xdotool key ctrl+Return
sleep 0.6
check $'Ready\tReady\nReady\tReady'
xdotool key ctrl+z
sleep 0.5
select_block
xdotool type --delay 90 '=B2*2'
sleep 0.3
xdotool key ctrl+Return
sleep 0.6
check $'4\t600\n6\t1500'
xdotool key ctrl+z
sleep 0.5
xdotool key ctrl+y
sleep 0.5
save_changed_workbook "$scratch/book.xlsx"
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
for ref in B2 C2 B3 C3; do
    grep -Fq "\"input\": \"=$ref*2\"" "$scratch/book.json"
done
echo 'Four relative formulas survived undo, redo and XLSX reload.'
kill "$app"
wait "$app" || true
cp examples/見積書.xls "$scratch/estimate.xls"
"$binary" --open "$scratch/estimate.xls" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool mousemove --window "$window" 63 167 click 1
sleep 0.3
xdotool key ctrl+a
xdotool type --delay 80 'C13:C15'
xdotool key Return
sleep 0.4
xdotool type --delay 90 '=A13*2'
sleep 0.3
xdotool key ctrl+Return
sleep 0.5
check $'2\n4\n6'
save_changed_workbook "$scratch/estimate.xls"
"$binary" --inspect "$scratch/estimate.xls" >"$scratch/estimate.json"
python3 - "$scratch/estimate.json" <<'CHECK'
import json, sys
with open(sys.argv[1], encoding='utf-8') as book:
    cells = json.load(book)['content']['Sheets'][0]['cells']
print([(k,cells[k]["input"],cells[k]["value"]) for k in ["C13","C14","C15","C9"]])
for i in range(13, 16):
    assert cells[f'C{i}']['input'] in (f'=A{i}*2', f'=(A{i}*2)')
assert cells['C9']['value'] == '132528'
print('XLS quantity formulas and recalculated estimate verified.')
CHECK
ISOLATED
