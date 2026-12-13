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
"令和元年5月1日,２０２４／２／２９　９：３０,2023/2/29",,,残す
"平成31年4月30日,2026-04-01,01/02/03",,,控え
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
click 825 63
xdotool key ctrl+z
sleep 0.5
click 825 63
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json,sys
with open(sys.argv[1], encoding='utf-8') as f:
    sheet = json.load(f)['content']['Sheets'][0]
cells = sheet["cells"]
assert sheet["widths"]["2"] > sheet["default_column_width"], sheet.keys()
print({k:(v['value'],v['value_type']) for k,v in cells.items()})
from datetime import date
for key,day,label in [
    ('A2', date(2019,5,1),'令和元年5月1日'),
    ('A3', date(2019,4,30),'平成31年4月30日'),
    ('B2', date(2024,2,29),'2024/02/29 09:30'),
    ('B3', date(2026,4,1),'2026-04-01'),
]:
    expected=(day-date(1899,12,30)).days + (9.5/24 if key=='B2' else 0)
    assert cells[key]['value_type']==1 and abs(float(cells[key]['value'])-expected)<1e-8,key
    assert cells[key]['display']==label,(key,cells[key]['display'])
for key,value in [('C2','2023/2/29'),('C3','01/02/03'),('D2','残す')]:
    assert cells[key]['value_type']==2 and cells[key]['value']==value,key
PY
ISOLATED
