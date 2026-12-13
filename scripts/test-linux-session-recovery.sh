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
export PATH="$scratch:$PATH" RECOVERY_COPY="$scratch/recovered.xlsx"
printf '%s\n' '#!/bin/sh' 'echo "$RECOVERY_COPY"' >"$scratch/zenity"
chmod +x "$scratch/zenity"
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
# A saved tab should reopen the new disk version, not stale session cells.
cp examples/請求書.xlsx "$book"
launch
xdotool key --delay 150 ctrl+Home ctrl+c
sleep 0.5
timeout 3 xclip -selection clipboard -o | grep -F '御 請 求 書'
enter_value UnsavedInvoice
crash
# Replace the file while the draft is unsaved. Never splice the replacement
# into the recovered workbook or overwrite it on Ctrl+S.
cp examples/見積書.xlsx "$book"
launch
xdotool getwindowname "$window" | grep -F '復旧版'
xdotool key ctrl+s
sleep 0.8
cmp "$book" examples/見積書.xlsx
xdotool key ctrl+Home Down
enter_value StillUnsaved
crash
# Explicitly opening the changed path must bring up the actual disk file
# alongside the draft, even when both tab records have the same path.
export XDG_STATE_HOME="$scratch/compare-state"
mkdir -p "$XDG_STATE_HOME/wxele"
cp "$scratch/state/wxele/session.json" "$XDG_STATE_HOME/wxele/"
launch --open "$book"
xdotool key --delay 150 ctrl+Home ctrl+c
sleep 0.5
timeout 3 xclip -selection clipboard -o | grep -F '御 見 積 書'
python3 - "$XDG_STATE_HOME/wxele/session.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as session:
    state = json.load(session)
draft, current = state["docs"]
assert draft["path"] == current["path"]
assert draft["recovery_conflict"] and draft["dirty"]
assert not current.get("recovery_conflict") and not current["dirty"]
assert state["active"] == 1
PY
crash
export XDG_STATE_HOME="$scratch/state"
launch
xdotool getwindowname "$window" | grep -F '復旧版'
xdotool key ctrl+shift+s
sleep 1
"$binary" --inspect "$scratch/recovered.xlsx" >"$scratch/recovered.json"
grep -Fq UnsavedInvoice "$scratch/recovered.json"
grep -Fq StillUnsaved "$scratch/recovered.json"
grep -Fq 'お支払期限' "$scratch/recovered.json"
cmp "$book" examples/見積書.xlsx
echo "A changed original stayed intact; recovered the invoice as a new workbook."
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
