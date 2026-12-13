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
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
printf '商品,数量,単価,売上\n鉛筆,3,120,\n定規,2,250,\n' >"$scratch/source.csv"
launch "$scratch/source.csv"
keys ctrl+Home Down Right Right Right
xdotool type --delay 180 "=B2*C2"
keys Return
keys ctrl+b
keys Up ctrl+c
keys Down
keys ctrl+shift+v
sleep 1
# Replace a still-active internal copy with tab-separated external values.
if [[ ${2:-} == keyboard ]]; then
    keys ctrl+Home Down Down Down
else
    xdotool mousemove --window "$window" 80 308
    sleep 0.3
    xdotool click 1
    sleep 0.6
fi
keys ctrl+i
printf '00123\t=2+3\t-15.25\t東京\n00045\t=1+1\t1200\t大阪' | xclip -selection clipboard -i
sleep 0.35
keys ctrl+shift+v
sleep 2
keys ctrl+z
keys ctrl+y
keys ctrl+s
book="$scratch/book.xlsx"
for attempt in {1..60}; do
    [[ -s $book ]] && break
    sleep 0.15
done
"$binary" --inspect "$book" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    cells = json.load(f)["content"]["Sheets"][0]["cells"]
for key, cell in cells.items():
    print(key, cell["input"], cell["value"], cell["value_type"])
assert cells["D2"]["input"] == "=B2*C2"
assert cells["D3"]["input"] == "360" and cells["D3"]["style"]["bold"]
assert cells["A4"]["style"]["italic"]
for key, value in {"A4":"00123", "A5":"00045", "B4":"=2+3", "B5":"=1+1", "D4":"東京", "D5":"大阪"}.items():
    assert cells[key]["value_type"] == 2 and cells[key]["value"] == value
for key, value in {"C4":"-15.25", "C5":"1200"}.items():
    assert cells[key]["value_type"] == 1 and cells[key]["value"] == value
PY
ISOLATED
