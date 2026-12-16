#!/usr/bin/env bash
# Same XLSX and operations as the private Windows roster scenarios.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PYTHONPATH=scripts WINIT_X11_SCALE_FACTOR=1
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
click() {
    xdotool mousemove --window "$window" "$1" "$2" sleep .2 click 1 sleep .5
}
for mode in short tall; do
    book="$scratch/$mode.xlsx"
    python3 -B -c 'import roster_fixture as r, sys; r.create(sys.argv[1])' "$book"
    "$1" --open "$book" --ribbon データ &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    if [[ $mode == short ]]; then
        xdotool windowsize --sync "$window" 1280 720
    else
        xdotool windowsize --sync "$window" 1460 940
    fi
    sleep 1
    if [[ ${2:-} == update ]]; then
        xdotool key --delay 140 ctrl+Home Right Down
        printf 'こまづ' | xclip -selection clipboard -i
        xdotool key ctrl+v sleep .5 key Escape
    fi
    xdotool key --delay 140 ctrl+Home shift+Down shift+Down shift+Down shift+Right
    sleep .5
    if [[ $mode == short ]]; then click 974 111; else click 1154 158; fi
    if [[ ${2:-} == update ]]; then
        xdotool key --delay 140 ctrl+Home Right Down
        printf 'こまつ' | xclip -selection clipboard -i
        xdotool key ctrl+v sleep .5 key Escape
        xdotool key --delay 140 ctrl+Home shift+Down shift+Down shift+Down shift+Right
        sleep .5
        if [[ $mode == short ]]; then click 890 111; else click 1070 158; fi
        xdotool key --delay 300 ctrl+z ctrl+y
        sleep .6
        save_changed_workbook "$book"
        python3 -B - "$book" <<'CHECK'
import sys, zipfile, xml.etree.ElementTree as ET
from roster_fixture import SHEET
with zipfile.ZipFile(sys.argv[1]) as book:
    cell = ET.fromstring(book.read(SHEET)).find(".//{*}c[@r='A2']")
    if cell.get("t") == "s":
        cell = ET.fromstring(book.read("xl/sharedStrings.xml"))[int(cell.findtext("{*}v"))]
    readings = [run.findtext("{*}t") for run in cell.findall(".//{*}rPh")]
    assert readings == ["こまつ"], readings
CHECK
    fi
    xdotool key --delay 140 ctrl+Home shift+Down shift+Down shift+Down shift+Right shift+Right
    sleep .5
    click 357 71
    if [[ $mode == short ]]; then click 416 71; else click 357 92; fi
    click 273 63
    xdotool key --delay 300 ctrl+z ctrl+y
    sleep .5
    save_changed_workbook "$book"
    python3 -B -c 'import roster_fixture as r, sys; r.verify(*sys.argv[1:])' "$1" "$book"
    stop
    if [[ -n ${WXELE_ROSTER_OUTPUT:-} ]]; then
        (set -C; cat "$book" >"$WXELE_ROSTER_OUTPUT/$mode.xlsx")
    fi
done
ISOLATED
