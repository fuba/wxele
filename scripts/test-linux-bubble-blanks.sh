#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 2800x1000x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export WINIT_X11_SCALE_FACTOR=1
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
xdotool windowsize --sync "$window" 2750 940
sleep 1.5
click() {
    xdotool mousemove --window "$window" "$1" "$2" sleep .25 click 1
    sleep .6
}
click 480 525
click 938 19
click 2450 48
click 2450 88
save_changed_workbook "$book"
check_points 2
click 2413 68
save_changed_workbook "$book"
check_points 3
ISOLATED
