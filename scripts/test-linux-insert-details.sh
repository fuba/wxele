#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
binary=$1
scratch=$(mktemp -d)
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
select_range() {
    xdotool mousemove --window "$window" 63 167 sleep .25 click 1 sleep .25 key ctrl+a
    xdotool type --delay 90 "$1"
    xdotool key Return
    sleep .5
}
for ext in xlsx xls; do
    export XDG_STATE_HOME="$scratch/state-$ext" XDG_CONFIG_HOME="$scratch/config-$ext" ICED_BACKEND=tiny-skia
    book="$scratch/details.$ext"
    cp "examples/見積書.$ext" "$book"
    "$binary" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
    select_range A13:F14
    xdotool key ctrl+c
    sleep .5
    select_range A23
    xdotool key --delay 180 shift+F10 Down Down Down Down Down Down Down Down Return
    sleep .7
    save_changed_workbook "$book"
    stop
    "$binary" --inspect "$book" >"$scratch/details.json"
    "$binary" --export-print "$book" "$scratch/$ext.pdf" | grep '^1 pages,'
    python3 -B - "$scratch/details.json" "$scratch/$ext.pdf" <<'PY'
import json, runpy, sys
from pathlib import Path
s = json.loads(Path(sys.argv[1]).read_text())["content"]["Sheets"][0]
cells = s["cells"]
for key, expected in [('F25',220000), ('C9',242000), ('A23',11), ('A24',12), ('F23',30000), ('F24',60000)]:
    cell = cells[key]
    print(key, cell["input"], cell["value"])
    assert float(cell["value"]) == expected
assert s["print"]["range"] == "A1:F31"
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
ops = list(commands(Path(sys.argv[2])))
text = ''.join(v for v in ops if isinstance(v,str))
assert ops[1] == b"0 0 595.28 841.89" and "¥242,000" in text, text
PY
done
ISOLATED
