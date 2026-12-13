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
地域,部門,番号
東京,,1
,営業,2
大阪,,3
,,4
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
xdotool key --delay 130 ctrl+Home Down shift+Right shift+Down shift+Down shift+Down
sleep 0.4
click 885 63
xdotool key ctrl+z
sleep 0.5
click 885 63
xdotool key ctrl+s
for attempt in {1..60}; do
    [[ -s "$scratch/book.xlsx" ]] && break
    sleep 0.15
done
test -s "$scratch/book.xlsx"
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json,sys
with open(sys.argv[1], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
assert [cells[f'A{i}']['input'] for i in range(2,6)] == ['東京','東京','大阪','大阪']
assert not cells.get('B2',{}).get('input')
assert all(cells[f'B{i}']['input']=='営業' for i in range(3,6))
PY
ISOLATED
