#!/usr/bin/env bash
set -euo pipefail

# Only send events to the private X server, even when run from a Wayland session.
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' \
    bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book=$scratch/sales.xlsx
cp -- "$2" "$book"
app=
cleanup() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
launch() {
    "$binary" "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app" | head -1)
    xdotool windowfocus --sync "$window"
    sleep 1
}
enter_value() {
    xdotool type --delay 80 "$1"
    xdotool key Return
    for attempt in {1..50}; do
        if grep -q "$1" "$XDG_STATE_HOME/wxele/session.json" 2>/dev/null; then return; fi
        sleep 0.1
    done
    echo "Missing recovery value: $1" >&2
    exit 1
}
crash() {
    kill -KILL "$app"
    wait "$app" 2>/dev/null || true
    app=
}
launch --open "$book"
xdotool key ctrl+Home
enter_value RecoveredItem
crash
cmp "$book" "$2"
launch
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$book" | grep -F RecoveredItem
crash
export XDG_STATE_HOME="$scratch/new-state"
launch
enter_value UnsavedItem
crash
launch
xdotool key ctrl+Home Down
enter_value SecondItem
grep -q UnsavedItem "$XDG_STATE_HOME/wxele/session.json"
echo "Recovered edits in both existing and untitled workbooks."
ISOLATED
