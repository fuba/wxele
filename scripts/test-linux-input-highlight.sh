#!/usr/bin/env bash
set -euo pipefail
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
export scratch
xvfb-run -a -s "-screen 0 1600x1050x24 -nolisten tcp -fbdir $scratch" bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
book="$scratch/form.xlsx"
python3 -B scripts/protected_sheet.py "$book"
"$1" --open "$book" --ribbon 表示 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app" | head -1)
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1.5
click() {
    xdotool mousemove --window "$window" "$1" 65
    sleep .25
    xdotool click 1
    xdotool mousemove --window "$window" 800 450
    sleep .6
}
xdotool key --delay 160 ctrl+Home Right
xdotool mousemove --window "$window" 800 450
sleep .6
cp "$scratch/Xvfb_screen0" "$scratch/on"
click 260
cp "$scratch/Xvfb_screen0" "$scratch/off"
click 260
cp "$scratch/Xvfb_screen0" "$scratch/restored"
[[ $(xdotool getwindowname "$window") != *' * — '* ]]
python3 - "$scratch" <<'PY'
from pathlib import Path
import struct, sys
root = Path(sys.argv[1])
def pixels(name):
    data = (root / name).read_bytes()
    header = struct.unpack(">25I", data[:100])
    start = header[0] + 12 * header[19]
    assert header[11] == 32
    return [data[start+y*header[12]:start+y*header[12]+1400*4] for y in range(190, 400)]
on, off, restored = map(pixels, ("on", "off", "restored"))
assert on == restored, "Input markers did not return after toggling twice"
# The protected sample has three editable cells, A1, D1 and E2.
# At 100% the formula view doubles the 64px columns, starting at x=44.
# Check the two rows independently so a blue bar crossing both rows fails.
def markers(y):
    first, second = on[y-190], off[y-190]
    return [col for col in "ABCDEFG" if changed(first, second, col)]
def changed(first, second, col):
    x = 44 + (ord(col) - ord("A")) * 128 + 32
    return first[x*4:x*4+3] != second[x*4:x*4+3]
assert markers(202) == ["A", "D"], markers(202)
assert markers(222) == ["E"], markers(222)
assert not markers(242)
print("Only A1, D1 and E2 are highlighted")
PY
# Jump from locked B1 and start typing without an extra click.
click 340
xdotool key --delay 160 7 Tab 3 0 Tab 8 Return
sleep .5
source scripts/linux-save-check.sh
save_changed_workbook "$book"
"$1" --inspect "$book" > "$scratch/model.json"
"$1" --export-print "$book" "$scratch/report.pdf"
python3 -B - "$book" "$scratch/model.json" "$scratch/report.pdf" <<'PY'
from scripts import protected_sheet
import json, sys
cells = json.load(open(sys.argv[2]))["content"]["Sheets"][0]["cells"]
protected_sheet.verify(sys.argv[1], cells)
protected_sheet.verify_print(sys.argv[3])
PY
ISOLATED
