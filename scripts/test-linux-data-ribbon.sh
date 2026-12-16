#!/usr/bin/env bash
# Check the actual column header position and use the compact Data controls.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 2200x1380x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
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
print(next(y for y in range(100,476) if pixels[y:y+24] == [0xe3eaef] * 24))
PY
}
click() {
    xdotool mousemove --window "$window" "$(( $1 * scale / 100 ))" "$(( $2 * scale / 100 ))" click 1
    sleep .5
}
for scale in ${WXELE_TEST_SCALES:-100 125 150}; do
    export WINIT_X11_SCALE_FACTOR="$((scale / 100)).$((scale % 100))"
    cp examples/売上集計.xlsx "$scratch/sales.xlsx"
    "$1" --open "$scratch/sales.xlsx" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    for width in 1440 1280; do
        height=720
        if ((width == 1440)); then height=900; fi
        xdotool windowsize --sync "$window" "$((width * scale / 100))" "$((height * scale / 100))"
        sleep .9
        home=$(header)
        click 747 18
        data=$(header)
        echo "$width at $scale%: Home $home Data $data"
        test "$home" = "$data"
        ((home <= 150 * scale / 100))
        click 310 18
        test "$(header)" = "$home"
    done
    click 747 18
    # Keep B1 as a header and sort the quantities in B2:B4.
    xdotool key --delay 160 ctrl+Home Right shift+Down shift+Down shift+Down
    click 357 72
    click 273 59
    xdotool key --delay 150 ctrl+Home Right shift+Down shift+Down shift+Down ctrl+c
    sleep .5
    result=$(timeout 4 xclip -selection clipboard -o)
    echo "$result"
    test "$result" = $'数量\n2\n3\n5'
    # Filtering adds a save action. The rightmost Sheet command must still fit.
    xdotool key --delay 150 Escape ctrl+Home
    click 510 49
    xdotool key 3
    sleep .4
    click 614 58
    test "$(header)" = "$home"
    click 1230 58
    detail=$(header)
    ((detail > home))
    click 59 58
    test "$(header)" = "$home"
    stop
done
ISOLATED
