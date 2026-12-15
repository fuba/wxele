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
key=${3:-ctrl+c}
case "$key" in ctrl+c|ctrl+x|menu-copy|menu-cut|menu-padding-clear|menu-padding-clear-text|drag-copy) ;; *) exit 2 ;; esac
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config"
export XDG_STATE_HOME="$scratch/state"
export ICED_BACKEND=tiny-skia
unset WAYLAND_DISPLAY
book="$scratch/clipboard.${sample##*.}"
cp -- "$sample" "$book"

"$binary" --open "$book" >&2 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15s xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
if [[ "$key" == menu-padding-clear* ]]; then xdotool windowsize --sync "$window" 1460 940; fi
sleep 0.5

# Centers of the fixture's first three rows at 96 dpi.
source_y=266
second_y=286
destination_y=306
menu_row_height=34
menu_padding=4

open_menu() {
    local anchor_y=$1
    xdotool mousemove --window "$window" 80 "$anchor_y"
    sleep 0.15
    xdotool click 3
    sleep 0.2
}

click_menu_item() {
    local anchor_y=$1 item_index=$2
    local item_y=$((anchor_y + menu_padding + item_index * menu_row_height + menu_row_height / 2))
    xdotool mousemove --window "$window" 110 "$item_y"
    sleep 0.15
    xdotool click 1
}

# Return to the first cell before clicking the fixture's source row.
xdotool key ctrl+Home
if [[ "$key" == menu-padding-clear* ]]; then
    open_menu "$source_y"
    # Clear Contents must remain clickable after pressing the menu padding.
    xdotool mousemove --window "$window" 82 "$((source_y + 2))"
    sleep 0.15
    xdotool click 1
    # Text cells also offer the phonetic editor.
    item=8
    if [[ "$key" == menu-padding-clear-text ]]; then item=9; fi
    click_menu_item "$source_y" "$item"
elif [[ "$key" == menu-* ]]; then
    # Cut and Copy are the second and third rows of the cell menu.
    item=2
    if [[ "$key" == menu-cut ]]; then
        item=1
    fi
    open_menu "$source_y"
    click_menu_item "$source_y" "$item"
elif [[ "$key" == drag-copy ]]; then
    xdotool mousemove --window "$window" 80 "$source_y"
    sleep 0.15
    xdotool mousedown 1
    sleep 0.15
    xdotool mousemove --window "$window" 80 "$second_y"
    sleep 0.15
    xdotool mouseup 1 key ctrl+c
else
    # Keep the mouse press and release together to exercise a short click.
    xdotool mousemove --window "$window" 80 "$source_y" click 1 key "$key"
fi
sleep 0.3
if [[ "$key" == menu-padding-clear* ]]; then
    :
elif [[ "$key" == menu-* ]]; then
    # Paste is the fourth row of the destination cell menu.
    open_menu "$destination_y"
    click_menu_item "$destination_y" 3
else
    xdotool mousemove --window "$window" 80 "$destination_y" click 1 key ctrl+v
fi
sleep 0.4
xdotool key ctrl+s
sleep 0.5
"$binary" --inspect "$book"
