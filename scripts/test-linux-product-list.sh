#!/usr/bin/env bash
set -euo pipefail

# Fixture: examples/売上集計.xlsx. Never direct simulated input to the user's display.
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
tab=ホーム
if [[ ${3:-} == header125 ]]; then tab=データ; fi
if [[ ${3:-} == filter125 || ${3:-} == header125 ]]; then
    export WINIT_X11_SCALE_FACTOR=1.25
fi
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
# This scenario exercises the full two-row toolbar and its cell coordinates.
mkdir -p "$XDG_STATE_HOME/wxele"
printf false > "$XDG_STATE_HOME/wxele/sheet-home-single-row"
book=$scratch/products.xlsx
cp -- "$2" "$book"
"$binary" --open "$book" --ribbon "$tab" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 720
sleep 1
key() {
    xdotool key --delay 80 "$@"
    sleep 0.25
}
if [[ -n ${3:-} ]]; then
    xdotool windowsize --sync "$window" 1460 940
    sleep .5
    drag() {
        xdotool mousemove --window "$window" "$1" "$2" sleep .16 mousedown 1 sleep .15 mousemove --window "$window" "$3" "$4" sleep .16 mouseup 1 sleep .4
    }
    if [[ $3 == filter125 || $3 == header125 ]]; then
        # Physical X11 coordinates at 125% scale. Select Tiếng Việt, then B4.
        click_cell() {
            xdotool mousemove --window "$window" "$1" "$2" sleep .15 click 1 sleep .45
        }
        if [[ $3 == header125 ]]; then
            click_cell 337 95
            click_cell 296 232
            click_cell 362 471
            click_cell 365 271
            key ctrl+c
            [[ $(timeout 3 xclip -selection clipboard -o) == 数量 ]] || {
                echo "The quantity heading is missing after filtering" >&2
                exit 1
            }
            click_cell 365 301
        else
            click_cell 296 248
            click_cell 362 487
            click_cell 365 281
        fi
        key ctrl+c
        [[ $(timeout 3 xclip -selection clipboard -o) == 2 ]] || {
            echo "Expected the filtered B4 quantity to be 2 before editing" >&2
            exit 1
        }
        key 7 Return
        save_changed_workbook "$book"
        python3 scripts/verify_sales_edit.py "$book" --filtered
        exit 0
    fi
    drag 292 254 293 254
    key 7 Return
    case "$3" in
        mouse) drag 300 255 301 308 ;;
        reverse) drag 300 308 301 255 ;;
        handle) drag 300 255 301 255; drag 337 267 337 308 ;;
        *) exit 2 ;;
    esac
    drag 252 199 292 199
    if [[ $3 != handle ]]; then key ctrl+d; fi
    save_changed_workbook "$book"
    python3 scripts/verify_sales_edit.py "$book"
    exit 0
fi
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.1
    xdotool click 1
    sleep 0.2
}
save_check() {
    save_changed_workbook "$book"
    "$binary" --inspect "$book" > "$scratch/check.json"
    if grep -Fq "\"input\": \"$1\"" "$scratch/check.json"; then return; fi
    echo "Missing saved input: $1" >&2
    grep -E '"input"|"display"' "$scratch/check.json" >&2
    exit 1
}
key ctrl+Home Down
printf 'Pen東京\t4\t120\nPen韓国\t3\t200\nViệt🦀\t2\t300' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
key ctrl+v
save_check Pen東京
grep -Fq 'Việt🦀' "$scratch/check.json"
echo 'Pasted three Unicode rows.'
key ctrl+Home Down Right Right Right Down
key shift+Down Delete
save_check '=B2*C2'
if grep -Fq '"input": "=B4*C4"' "$scratch/check.json"; then
    echo 'Delete did not clear the target cells.' >&2
    exit 1
fi
# Fill D3 from D2, then move one column from the still-active D3 to E3.
key ctrl+Home Down Right Right Right Down ctrl+d Right ctrl+r
save_check '=C3*D3'
grep -Fq '"input": "=B3*C3"' "$scratch/check.json"
key ctrl+z ctrl+z
save_check '=B2*C2'
if grep -Eq '"input": "=(C3\*D3|B3\*C3)"' "$scratch/check.json"; then
    echo 'Undo did not restore the single-cell fill destinations.' >&2
    exit 1
fi
echo 'Filled from above and left without selecting the source cells.'
key ctrl+Home Down Right Right Right
key shift+Down shift+Down ctrl+d
save_check '=B4*C4'
grep -Fq '"display": "1680"' "$scratch/check.json"
echo 'Restored relative formulas and verified the total.'
key ctrl+Home Down Right Right Right
key shift+Down shift+Down shift+Right ctrl+r
save_check '=C4*D4'
key ctrl+z
save_check '=B4*C4'
if grep -Fq '"input": "=C4*D4"' "$scratch/check.json"; then
    echo 'Undo did not remove the rightward fill.' >&2
    exit 1
fi
echo 'Copied formulas to the right and undid the fill.'
key ctrl+Home Down
key ctrl+h
xdotool type --delay 80 Pen
click 330 68
xdotool type --delay 80 Ink
click 484 68
save_check Ink東京
grep -Fq 'Pen韓国' "$scratch/check.json"
key ctrl+z
save_check Pen東京
echo 'Range replacement kept the second match intact.'
click 568 68
save_check Ink東京
grep -Fq 'Ink韓国' "$scratch/check.json"
key ctrl+z
save_check Pen東京
grep -Fq 'Pen韓国' "$scratch/check.json"
echo 'Sheet replacement changed both rows.'
click 660 68
save_check Ink東京
grep -Fq 'Ink韓国' "$scratch/check.json"
key ctrl+z
save_check Pen東京
grep -Fq 'Pen韓国' "$scratch/check.json"
grep -Fq '"display": "1680"' "$scratch/check.json"
echo 'Replaced both matches and undid only the replacement.'
click 310 16
xdotool mousemove --window "$window" 150 365
xdotool click --repeat 4 5
sleep 0.4
xdotool mousemove --window "$window" 252 199
sleep 0.2
xdotool mousedown 1
xdotool mousemove --window "$window" 292 199
sleep 0.2
xdotool mouseup 1
sleep 0.3
key ctrl+Home
click 275 250
xdotool type --delay 80 WideItem
key Return
save_check WideItem
grep -Fq '"display": "1680"' "$scratch/check.json"
grep -A1 '"widths": {' "$scratch/check.json" | grep -Eq '"1": 18[45678][.,]'
echo 'Resized column A after scrolling and selected its extended area.'
# Enter leaves quick entry active. Ctrl+D must not divert arrows to the formula bar.
key ctrl+Home Right Down 7 Return
key ctrl+d Right Right Right ctrl+r
save_check '=C3*D3'
python3 - "$scratch/check.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as saved:
    sheet = json.load(saved)["content"]["Sheets"][0]
assert sheet["active_cell"] == [3, 5], sheet.get("active_cell")
cells = sheet["cells"]
assert cells["B2"]["input"] == cells["B3"]["input"] == "7"
assert cells["E3"]["input"] == "=C3*D3"
print("Verified quick entry and both fill directions without reopening.")
PY
# Edit B2, clear B3 twice, undo, redo, then fill E3 from D3 again.
key ctrl+Home Right Down 8 Return
key Delete Delete ctrl+z ctrl+y
key Right Right Right ctrl+r
save_check '=C3*D3'
python3 - "$scratch/check.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as saved:
    sheet = json.load(saved)["content"]["Sheets"][0]
assert sheet["active_cell"] == [3, 5], sheet.get("active_cell")
cells = sheet["cells"]
assert cells["B2"]["input"] == "8"
assert not cells.get("B3", {}).get("input")
assert cells["E3"]["input"] == "=C3*D3"
print("Verified quick entry after clear, empty clear, undo and redo.")
PY
ISOLATED
