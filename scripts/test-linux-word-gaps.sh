#!/usr/bin/env bash
set -euo pipefail
binary=$(realpath "$1")
folder=$(realpath -m "$2")
check="$(dirname "$0")/check-word-gaps.py"
python3 -B "$check" "$folder" "${@:3}"
xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$binary" "$folder" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
cleanup() {
    if [[ -n ${app:-} ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" || true
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
export PATH="$scratch:$PATH" XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state"
export ICED_BACKEND=tiny-skia SAVE_TO="$2/delivery.doc"
printf '%s\n' '#!/bin/sh' 'echo "$SAVE_TO"' > "$scratch/zenity"
chmod +x "$scratch/zenity"
"$1" --portable-fonts --open "$2/delivery.docx" &
app=$!
window=$(timeout 20 xdotool search --sync --onlyvisible --pid "$app" | head -1)
xdotool windowfocus --sync "$window" sleep 4 key ctrl+shift+s
timeout 20 bash -c 'until test -s "$SAVE_TO"; do sleep .2; done'
sleep .5
ISOLATED
python3 -B "$check" "$folder" --binary "$binary"
