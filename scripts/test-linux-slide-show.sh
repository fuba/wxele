#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
cp examples/紹介.pptx "$scratch/show.pptx"
"$1" --open "$scratch/show.pptx" --ribbon ホーム &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 800
sleep 1
expect() {
    for i in {1..35}; do
        sleep 0.12
        actual=$(xdotool getwindowname "$window")
        if [[ $actual = *"$1"* ]]; then echo "$actual"; return 0; fi
    done
    echo "Expected $1, found $actual" >&2
    exit 1
}
expect show.pptx
xdotool key F5
expect '上映中 1 / 2'
xdotool key Right
expect '上映中 2 / 2'
xdotool key Escape
expect show.pptx
xdotool key --delay 120 shift+F5
expect '上映中 2 / 2'
xdotool mousemove --window "$window" 400 300 click 3
expect '上映中 1 / 2'
xdotool key b
sleep 0.5
xdotool key space
expect '上映中 1 / 2'
xdotool click 1
expect '上映中 2 / 2'
xdotool key Home
expect '上映中 1 / 2'
xdotool key End
expect '上映中 2 / 2'
xdotool key Next
expect show.pptx
cmp examples/紹介.pptx "$scratch/show.pptx"
kill "$app"
wait "$app" || true
export XDG_STATE_HOME="$scratch/legacy-state"
legacy=research/compatibility-fixtures/apache-poi/basic_test_ppt_file.ppt
cp "$legacy" "$scratch/legacy.ppt"
"$1" --open "$scratch/legacy.ppt" --ribbon ホーム &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
expect legacy.ppt
xdotool key F5
expect '上映中 1 /'
xdotool key Escape
expect legacy.ppt
cmp "$legacy" "$scratch/legacy.ppt"
ISOLATED
