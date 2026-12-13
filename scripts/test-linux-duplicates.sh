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
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
printf "地域,商品,売上,,別表\n東京,鉛筆,100,,1\n大阪,鉛筆,200,,2\n東京,鉛筆,300,,3\n東京,手帳,400,,4\n合計,,700,,5\n" >"$scratch/input.csv"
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
    sleep 0.4
}
click 255 49
xdotool type --delay 120 'A,B'
sleep 0.4
click 174 291
click 558 67
xdotool key ctrl+z
sleep 0.45
click 257 317
xdotool key ctrl+c
sleep 0.4
actual=$(timeout 3 xclip -selection clipboard -o)
echo "After undo C4=$actual"
test "$actual" = 300
click 558 67
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
values = {k: v['value'] for k, v in cells.items() if v['input']}
print(values)
assert [values[f'C{i}'] for i in range(1,5)] == ['売上','100','200','400']
assert values['B4'] == '手帳'
assert not any(f'{col}5' in values for col in 'ABC')
assert values['A6'] == '合計' and values['C6'] == '700'
assert [values[f'E{i}'] for i in range(2,7)] == list('12345')
PY
ISOLATED
