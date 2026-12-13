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
cat >"$scratch/input.csv" <<'CSV'
取込列,,,別表
"00123,""東京,大阪"",=1+2",,,残す
"00456,Việt Nam,👩‍💻",,,控え
CSV
"$binary" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool click 1
    sleep 0.45
}
split() {
    xdotool key --delay 150 ctrl+Home Down shift+Down
    sleep 0.4
    click 679 55
    click 655 80
}
split
xdotool key ctrl+z
sleep 0.5
xdotool key --delay 140 ctrl+Home Down ctrl+c
sleep 0.4
original=$(timeout 3 xclip -selection clipboard -o)
printf 'Restored %s\n' "$original"
[[ "$original" == *00123*東京*大阪*1+2* ]]
split
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
values = {k: v['value'] for k, v in cells.items() if v['input']}
print(values)
assert values == dict(A1='取込列', D1='別表', A2='00123', B2='東京,大阪', C2='=1+2', D2='残す',
                      A3='00456', B3='Việt Nam', C3='👩‍💻', D3='控え')
assert cells['C2']['value_type'] == 2
PY
ISOLATED
