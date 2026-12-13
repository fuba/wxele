#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
width=${2:-1280}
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
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
launch() {
    "$binary" --open "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" "$width" 720
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
printf "品番,金額,,別表\n00123,100,,99\n=1+2,20\n00123,50\n=1+2,3\n00123,10\n=1+2,4\n00123,7\n合計,194\n" >"$scratch/source.csv"
launch "$scratch/source.csv" --ribbon データ
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.5
}
# Open sheet management, return to Edit and create a summary.
if (( width < 1280 )); then click 924 62; else click 1084 62; fi
click 60 62
keys ctrl+Home Down Right
if (( width < 1280 )); then click 874 62; else click 1004 62; fi
# The old A1:B6 default would omit rows 7 and 8. Use the detected table
# directly, or request it again after overwriting the draft range.
if (( width < 1280 )); then
    click 140 49
    keys ctrl+a
    xdotool type --delay 100 "A1:B2"
    click 145 99
fi
click 262 60
keys ctrl+s
for attempt in {1..60}; do
    [[ -s $scratch/book.xlsx ]] && break
    sleep 0.15
done
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys
sheets = json.load(open(sys.argv[1]))["content"]["Sheets"]
assert sheets[-1]["name"] == "集計", [s["name"] for s in sheets]
cells = sheets[-1]["cells"]
assert not cells.get("A4", {}).get("input"), "Total row counted twice"
pairs = {cells[f"A{n}"]["display"]: cells[f"B{n}"]["value"] for n in (2, 3)}
print(pairs)
assert pairs == {"00123": "167", "=1+2": "27"}
assert all(cells[f"A{n}"]["value_type"] == 2 for n in (2, 3))
PY
ISOLATED
