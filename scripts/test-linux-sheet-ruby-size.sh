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
xdotool windowsize --sync "$window" 1460 940
sleep 1.5

move_pointer() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
}

focus_ruby_size() {
    move_pointer 1100 118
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
move_pointer 100 327
xdotool click 1
sleep 0.4
set_ruby_size 4.5
printf '['
save_and_inspect

move_pointer 100 278
xdotool mousedown 1
move_pointer 100 327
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
