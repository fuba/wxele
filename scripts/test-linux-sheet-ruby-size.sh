#!/usr/bin/env bash
set -euo pipefail

# Keep simulated input and clipboard operations on a dedicated X server.
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    # Some versions of xvfb-run combine stdout and stderr.
    exec xvfb-run --auto-servernum --server-args='-screen 0 1600x1000x24 -nolisten tcp' \
        bash -c 'exec 2>&3 3>&-; source "$1" "${@:2}"' wxele-gui-test "$0" "$@" 3>&2
fi

binary=$1
sample=$2
case "${3:-wide}" in
    wide) width=1460; height=940; ruby_x=1125; scale=100 ;;
    narrow) width=960; height=600; ruby_x=848; scale=100 ;;
    narrow125) width=960; height=600; ruby_x=848; scale=125 ;;
    narrow150) width=960; height=600; ruby_x=848; scale=150 ;;
    *) exit 2 ;;
esac
export WINIT_X11_SCALE_FACTOR="$((scale / 100)).$((scale % 100))"
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config"
export XDG_STATE_HOME="$scratch/state"
export ICED_BACKEND=tiny-skia
unset WAYLAND_DISPLAY
book="$scratch/ruby-size.${sample##*.}"
cp -- "$sample" "$book"

"$binary" --open "$book" --ribbon 'ホーム' >&2 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15s xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" "$((width * scale / 100))" "$((height * scale / 100))"
sleep 1.5

move_pointer() {
    xdotool mousemove --window "$window" "$(($1 * scale / 100))" "$(($2 * scale / 100))"
    sleep 0.2
}

focus_ruby_size() {
    move_pointer "$ruby_x" 123
    xdotool click 1
}

set_ruby_size() {
    focus_ruby_size
    xdotool key ctrl+a
    xdotool type --clearmodifiers "$1"
    xdotool key Return
    sleep 0.4
}

save_and_inspect() {
    xdotool key ctrl+s
    sleep 0.8
    "$binary" --inspect "$book"
}

# Select the second fixture row.
move_pointer 100 286
xdotool click 1
sleep 0.4
set_ruby_size 4.5
printf '['
save_and_inspect

move_pointer 100 237
xdotool mousedown 1
move_pointer 100 286
xdotool mouseup 1
sleep 0.4
set_ruby_size 3.5
printf ','
save_and_inspect

xdotool key ctrl+z
sleep 0.4
# Enter on the mixed selection without editing must preserve both sizes.
focus_ruby_size
xdotool key Return
sleep 0.4
printf ','
save_and_inspect
printf ']\n'
