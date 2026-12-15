#!/usr/bin/env bash
# Check the actual column header position when the contextual ribbon opens.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 2200x1380x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
if [[ ${2:-} != single ]]; then
# This scenario exercises the full two-row toolbar and its cell coordinates.
mkdir -p "$XDG_STATE_HOME/wxele"
printf false > "$XDG_STATE_HOME/wxele/sheet-home-single-row"
fi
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
samples=(図形レイアウト グラフ配置)
offset=0
if [[ ${2:-} == single ]]; then
    samples+=(画像とグラフ)
    offset=56
fi
for scale in ${WXELE_TEST_SCALES:-100 125 150}; do
export WINIT_X11_SCALE_FACTOR="$((scale / 100)).$((scale % 100))"
for sample in "${samples[@]}"; do
    cp "examples/$sample.xlsx" "$scratch/$sample.xlsx"
    "$1" --open "$scratch/$sample.xlsx" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    for width in 1280 1440; do
        height=720
        if ((width == 1440)); then height=900; fi
        xdotool windowsize --sync "$window" "$((width * scale / 100))" "$((height * scale / 100))"
        sleep .8
        if ((offset)) && [[ $(header) -gt $((150 * scale / 100)) ]]; then
            click "$((width-77))" 15
        fi
        home=$(header)
        case $sample in
            グラフ配置) click 700 "$((310-offset))" ;;
            図形レイアウト) click 144 "$((310-offset))" ;;
            画像とグラフ) click 180 390 ;;
        esac
        selected=$(header)
        click "$((width-30))" 66
        expanded=$(header)
        click "$((width-30))" 66
        standard=$(header)
        click 825 630
        returned=$(header)
        echo "$sample $width ${scale}% home=$home selected=$selected details=$expanded standard=$standard returned=$returned"
        (( home >= (183-offset) * scale / 100 && home <= (185-offset) * scale / 100 ))
        [[ $selected == "$home" && $expanded -gt $home && $standard == "$home" && $returned == "$home" ]]
    done
    stop
    cmp "examples/$sample.xlsx" "$scratch/$sample.xlsx"
done
done
ISOLATED
