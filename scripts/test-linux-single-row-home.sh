#!/usr/bin/env bash
# Check the actual column header position when the contextual ribbon opens.
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 2200x1380x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
app=
stop() {
    if [[ -n "$app" ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
header() {
    python3 - "$window" <<'PY'
import ctypes as c, sys
x = c.CDLL("libX11.so.6")
x.XOpenDisplay.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
x.XGetImage.restype = c.c_void_p
image = c.c_void_p(x.XGetImage(display, int(sys.argv[1]), 0, 0, 12, 500, -1, 2))
assert image.value
# The solid background of the select-all corner spans 30 logical pixels at standard zoom.
pixels = [x.XGetPixel(image, 7, y) & 0xffffff for y in range(500)]
print(next((y for y in range(100,476) if pixels[y:y+24] == [0xe3eaef] * 24), ""))
PY
}
# X11 acknowledges the resize before the application presents the new frame.
# Poll the actual column heading, without repeating the user action.
await_header() {
    local low=$1 high=${2:-$1} actual
    for attempt in {1..30}; do
        actual=$(header) || return 1
        if [[ -n $actual ]] && (( actual >= low && actual <= high )); then
            printf '%s\n' "$actual"
            return 0
        fi
        sleep .1
    done
    echo "$scale%: expected header at $low..$high, got ${actual:-none}" >&2
    return 1
}
click() {
    xdotool mousemove --window "$window" "$(( $1 * scale / 100 ))" "$(( $2 * scale / 100 ))" click 1
    sleep .5
}
cp examples/見積書.xlsx "$scratch/book.xlsx"
launch() {
    "$1" --open "$scratch/book.xlsx" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" "$((1280 * scale / 100))" "$((720 * scale / 100))"
    sleep 1
}
for scale in 100 125 150; do
    export WINIT_X11_SCALE_FACTOR="$((scale / 100)).$((scale % 100))"
    export XDG_STATE_HOME="$scratch/state-$scale"
    launch "$1"
    single=$(await_header "$((110 * scale / 100))" "$((150 * scale / 100))")
    xdotool windowsize --sync "$window" "$((1440 * scale / 100))" "$((900 * scale / 100))"
    sleep .55
    await_header "$single" >/dev/null
    xdotool windowsize --sync "$window" "$((1280 * scale / 100))" "$((915 * scale / 100))"
    sleep .55
    standard=$(await_header "$((single + 32 * scale / 100))" 475)
    echo "$scale% standard=$standard single=$single"
    (( standard - single >= 32 * scale / 100 ))
    xdotool windowsize --sync "$window" "$((1280 * scale / 100))" "$((720 * scale / 100))"
    sleep .55
    await_header "$single" >/dev/null
    click 1203 15
    await_header "$standard" >/dev/null
    stop
    launch "$1"
    await_header "$standard" >/dev/null
    click 1203 15
    await_header "$single" >/dev/null
    stop
    launch "$1"
    await_header "$single" >/dev/null
    # At each breakpoint the complete command row must fit without a scrollbar.
    for width in 960 1024 1240 1280 1440; do
        xdotool windowsize --sync "$window" "$((width * scale / 100))" "$((720 * scale / 100))"
        sleep .45
        await_header "$single" >/dev/null
        python3 - "$window" "$scale" "$width" <<'PYTHON'
import ctypes as c, sys
window, scale, width = map(int, sys.argv[1:])
x = c.CDLL("libX11.so.6")
x.XOpenDisplay.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
x.XGetImage.restype = c.c_void_p
w = width * scale // 100
image = c.c_void_p(x.XGetImage(display, window, 0, 0, w, scale, -1, 2))
assert image.value
for y in range(84 * scale // 100, 91 * scale // 100):
    occupied = sum((x.XGetPixel(image, col, y) & 0xffffff) != 0xffffff for col in range(0, w, 8))
    assert occupied < w // 16, (width, scale, y, occupied)
PYTHON
    done
    xdotool windowsize --sync "$window" "$((1280 * scale / 100))" "$((720 * scale / 100))"
    sleep .4
    click 1203 15
    await_header "$standard" >/dev/null
    stop
done
cmp examples/見積書.xlsx "$scratch/book.xlsx"
# Click Bold in the single row, save the disposable copy, and check the merged heading.
launch "$1"
click 1203 15
await_header "$single" >/dev/null
click 482 59
save_changed_workbook "$scratch/book.xlsx"
stop
"$1" --inspect "$scratch/book.xlsx" >"$scratch/check.json"
python3 - "$scratch/check.json" <<'PYTHON'
import json, sys
sheet = json.load(open(sys.argv[1]))["content"]["Sheets"][0]
heading = sheet["cells"]["A1"]
assert heading["display"].replace(" ", "") == "御見積書"
assert not heading["style"]["bold"]
assert "A1:D1" in sheet["merges"]
PYTHON
ISOLATED
