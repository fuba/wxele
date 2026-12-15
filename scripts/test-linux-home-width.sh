#!/usr/bin/env bash
# At minimum width, the entire row autofit button should be clickable.
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 2200x1380x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
# This scenario exercises the full two-row toolbar and its cell coordinates.
mkdir -p "$XDG_STATE_HOME/wxele"
printf false > "$XDG_STATE_HOME/wxele/sheet-home-single-row"
app=
stop() {
    if [[ -n "$app" ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
book="$scratch/book.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
with zipfile.ZipFile("examples/売上月報.xlsx") as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            data = data.replace(b'<row r="2" ', b'<row r="2" ht="60" customHeight="1" ')
            assert b'ht="60"' in data
        dst.writestr(name, data)
PY
export WINIT_X11_SCALE_FACTOR=1
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 960 600
sleep 1
xdotool mousemove --window "$window" 90 252 click 1
sleep .5
xdotool mousemove --window "$window" 922 108 sleep .25 click 1
sleep .5
save_changed_workbook "$book"
python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml"))
    row = sheet.find(".//{*}row[@r='2']")
    print(row.attrib)
    assert 0 < float(row.attrib["ht"]) < 60 and row.attrib["customHeight"] == "0"
PY
ISOLATED
