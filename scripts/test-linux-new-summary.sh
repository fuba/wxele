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
cp examples/売上集計.xlsx "$scratch/source.xlsx"
launch "$scratch/source.xlsx" --ribbon ファイル
xdotool mousemove --window "$window" 70 85
sleep 0.3
xdotool click 1
sleep 1
xdotool getwindowname "$window"
printf '品名\t数量\t単価\t金額\n鉛筆\t3\t120\n定規\t2\t250' | xclip -selection clipboard -i
sleep 0.3
keys ctrl+v
keys ctrl+Home Down Right Right Right
xdotool type --delay 180 "=B2*C2"
keys Return
keys Up ctrl+c Down ctrl+v
keys Escape Down alt+equal
# Enable bold on a mixed header, then undo italic only.
keys ctrl+Home ctrl+b
keys shift+Right shift+Right shift+Right
keys ctrl+b ctrl+u ctrl+i
keys ctrl+z
keys ctrl+Home Down ctrl+i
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
    style = cell["style"]
    print(key, cell["input"], cell["value"], style["bold"], style["italic"], style["underline"])
assert cells["A2"]["value"] == "鉛筆"
assert cells["A3"]["value"] == "定規"
assert cells["D2"]["value"] == "360"
assert cells["D3"]["value"] == "500"
assert cells["D4"]["value"] == "860"
assert cells["D2"]["input"] == "=B2*C2"
assert cells["D3"]["input"] == "=B3*C3"
assert cells["D4"]["input"] == "=SUM(D2:D3)"
for col in "ABCD":
    style = cells[col+"1"]["style"]
    assert style["bold"] and not style["italic"] and style["underline"] != "none"
assert cells["A2"]["style"]["italic"]
PY
stop
export XDG_STATE_HOME="$scratch/restart"
launch "$book"
keys ctrl+Home Down Down Down Right Right Right ctrl+c
actual=$(timeout 3 xclip -selection clipboard -o)
echo "Reopened total: $actual"
test "$actual" = 860
keys Escape ctrl+Home Down Down Right
keys 4 Return
keys ctrl+Home Down Down Down Right Right Right ctrl+c
actual=$(timeout 3 xclip -selection clipboard -o)
echo "Recalculated total: $actual"
test "$actual" = 1360
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
