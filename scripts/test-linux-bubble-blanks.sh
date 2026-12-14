#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
scale=${2:-100}
export WINIT_X11_SCALE_FACTOR="$((scale / 100)).$((scale % 100))"
binary=$1
book="$scratch/sales.xlsx"
python3 scripts/table_sales_fixture.py create "$scratch/source.xlsx" sort
python3 scripts/table_numeric_chart.py create "$scratch/source.xlsx" bubble sort
python3 - "$scratch/source.xlsx" "$book" <<'PY'
import re, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], "x") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            for row, value in [(2, '<c r="D2"><v>0</v></c>'), (3, ''),
                               (4, '<c r="D4" t="e"><v>#N/A</v></c>')]:
                data, count = re.subn(f'<c r="D{row}"[^>]*>.*?</c>'.encode(), value.encode(), data)
                assert count == 1
        dst.writestr(name, data)
PY
check_points() {
    "$binary" --export-print "$book" "$scratch/chart-$1.pdf" --chart 1
    python3 - "$scratch/chart-$1.pdf" "$1" <<'PY'
from pathlib import Path
import runpy, sys
ops = runpy.run_path("scripts/compare-business-prints.py")["commands"](Path(sys.argv[1]))
curves = sum(isinstance(op, bytes) and op.endswith(b" c") for op in ops)
assert curves == int(sys.argv[2]) * 4, (curves, sys.argv[2])
print("Printed bubbles:", curves // 4)
PY
}
check_points 1
"$binary" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" "$((960 * scale / 100))" "$((600 * scale / 100))"
sleep 1.5
click() {
    xdotool mousemove --window "$window" "$(($1 * scale / 100))" "$(($2 * scale / 100))" sleep .25 click 1
    sleep .6
}
click 480 525
click 899 19 # Reveal the contextual Series tab.
click 808 19
click 612 48
click 612 94
save_changed_workbook "$book"
check_points 2
click 557 71
save_changed_workbook "$book"
check_points 3
# The primary bubble controls must fit without scrolling the command strip.
click 731 49
xdotool key ctrl+a type --delay 100 150
click 805 56
click 731 73
click 731 119
click 703 97
click 300 102
xdotool key ctrl+a
xdotool type --delay 100 B2:B4
click 500 55
save_changed_workbook "$book"
python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as archive:
    chart = ET.fromstring(archive.read("xl/charts/wxele-chart0-0.xml"))
group = chart.find(".//{*}bubbleChart")
for field, expected in [("bubbleScale", "150"), ("sizeRepresents", "w"), ("showNegBubbles", "1")]:
    option = group.find("{*}" + field)
    assert option is not None and option.get("val") == expected, (field, ET.tostring(option) if option is not None else None)
size = group.findtext(".//{*}bubbleSize/{*}numRef/{*}f")
assert size.endswith("!$B$2:$B$4"), size
print("Minimum-width bubble scale, diameter, negative values and size range verified.")
PY
ISOLATED
