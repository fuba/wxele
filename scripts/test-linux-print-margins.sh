#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
export BOOK_EXT=${2:-xlsx}
[[ $BOOK_EXT == xls || $BOOK_EXT == xlsx ]] || exit 2
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.$BOOK_EXT"; exit 0 ;;
        --filename=*.pdf) echo "$TABLE_TEST_OUTPUT/preview.pdf"; exit 0 ;;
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
printf '商品,数量\n鉛筆,3\n' >"$scratch/source.csv"
launch "$scratch/source.csv"
keys ctrl+p
sleep 1
export MODE=${3:-preset}
if [[ $MODE == drag ]]; then
    xdotool mousemove --window "$window" 726 78 sleep 0.3 click 1 sleep 0.6
    drag() {
        xdotool mousemove --window "$window" "$1" "$2" sleep 0.2 mousedown 1 sleep 0.2 \
            mousemove --window "$window" "$3" "$4" sleep 0.4 mouseup 1 sleep 0.8
    }
    drag 478 213 528 213
    drag 695 136 695 166
else
    xdotool mousemove --window "$window" 153 77 sleep 0.3 click 1 sleep 0.6
    # Narrow profile, below the five uniform margins and Normal.
    xdotool mousemove --window "$window" 89 280 sleep 0.3 click 1
fi
sleep 1
keys Escape
book="$scratch/book.$BOOK_EXT"
save_changed_workbook "$book"
"$binary" --inspect "$book" > "$scratch/result.json"
python3 - "$scratch/result.json" "$book" <<'PY'
import json, math, os, sys, zipfile, xml.etree.ElementTree as ET
with open(sys.argv[1], encoding="utf8") as f:
    margins = json.load(f)["content"]["Sheets"][0]["print"]["margins"]
expected = dict(left=.25, right=.25, top=.75, bottom=.75, header=.3, footer=.3)
if os.environ["MODE"] == "drag":
    expected = dict(left=31/25.4, right=.5, top=23.7/25.4, bottom=.5, header=.2, footer=.2)
for side, inches in expected.items():
    assert math.isclose(margins[side], inches * 72, abs_tol=.001), margins
if sys.argv[2].endswith(".xlsx"):
    with zipfile.ZipFile(sys.argv[2]) as book:
        sheet, = [p for p in book.namelist() if "/worksheets/" in p and p.endswith(".xml")]
        raw = ET.fromstring(book.read(sheet)).find("{*}pageMargins")
        for side, inches in expected.items():
            assert math.isclose(float(raw.get(side)), inches, abs_tol=.00001)
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
