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
"00123,￥１，２３４,５．２％",,,残す
"00456,200円,=1+2",,,控え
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
click 754 63
xdotool key ctrl+z
sleep 0.5
click 754 63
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
print({k:(v['value'],v['value_type']) for k,v in cells.items()})
for key,value in [('A2','00123'),('A3','00456'),('C3','=1+2'),('D2','残す')]:
    assert cells[key]['value_type']==2 and cells[key]['value']==value,key
for key,value in [('B2',1234),('B3',200),('C2',0.052)]:
    assert cells[key]['value_type']==1 and float(cells[key]['value'])==value,key
assert cells['B2']['display']=='¥1,234'
assert cells['B3']['display']=='200円'
assert cells['C2']['display']=='5.2%'
PY
ISOLATED
