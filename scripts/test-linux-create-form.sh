#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
app=
stop() {
    if [[ -n "$app" ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
source scripts/linux-save-check.sh
launch() {
    "$binary" --open "$book" --ribbon 表示 &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app" | head -1)
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1.5
}
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep .2
    xdotool click 1
    sleep .5
}
select_cell() {
    click 63 149
    xdotool key ctrl+a
    xdotool type --delay 95 "$1"
    xdotool key Return
    sleep .5
}
verify() {
    "$binary" --inspect "$book" > "$scratch/check.json"
    python3 - "$scratch/check.json" "$1" <<'PY'
import json, sys
sheet = json.load(open(sys.argv[1]))["content"]["Sheets"][0]
cells = sheet["cells"]
print(sys.argv[2], sheet.get("sheet_protection"), cells["C14"]["value"], cells["F14"]["value"])
assert bool((sheet.get("sheet_protection") or [0])[0]) == (sys.argv[2] == "locked")
assert cells["C14"]["style"]["unlocked"]
assert cells["F14"]["style"]["formula_hidden"]
assert cells["F14"]["input"].startswith("=")
assert cells["C14"]["value"] == "6" and cells["F14"]["value"] == "90000"
PY
}
for ext in xlsx xls; do
    book="$scratch/form.$ext"
    cp "examples/見積書.$ext" "$book"
    launch
    select_cell C14
    click 255 65
    select_cell F14
    click 328 65
    click 414 65
    select_cell C14
    xdotool key --delay 180 6 Return
    sleep .5
    save_changed_workbook "$book"
    stop
    verify locked
    launch
    # Locked formula must survive attempts to overwrite or erase it.
    select_cell F14
    xdotool key --delay 180 9 Return
    sleep .4
    select_cell F14
    xdotool key Delete
    sleep .4
    click 414 65
    save_changed_workbook "$book"
    stop
    verify unlocked
done
ISOLATED
