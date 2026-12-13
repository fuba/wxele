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
    chmod u+w "$XDG_STATE_HOME/wxele" 2>/dev/null || true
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
# Simulate migration of the pre-digest session format.
python3 - "$XDG_STATE_HOME/wxele/session.json" "$book" <<'PY'
import hashlib, json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    state = json.load(f)
with open(sys.argv[2], "rb") as f:
    assert bytes(state["docs"][0].pop("source_sha256")) == hashlib.sha256(f.read()).digest()
with open(sys.argv[1], "w", encoding="utf-8") as f:
    json.dump(state, f)
PY
launch
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$book" | grep -F RecoveredItem
crash
python3 - "$XDG_STATE_HOME/wxele/session.json" "$book" <<'PY'
import hashlib, json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    state = json.load(f)
with open(sys.argv[2], "rb") as f:
    assert bytes(state["docs"][0]["source_sha256"]) == hashlib.sha256(f.read()).digest()
PY
# A saved tab should reopen the new disk version, not stale session cells.
# Pad the two valid ZIPs via the ZIP comment, then give them the same
# timestamp. Only their contents distinguish the two workbooks.
python3 - "$book" "$scratch/external.xlsx" <<'PY'
import os, shutil, sys, zipfile
files = ['examples/請求書.xlsx', 'examples/見積書.xlsx']
size = max(map(os.path.getsize, files)) + 32
for src, dst in zip(files, sys.argv[1:]):
    shutil.copyfile(src, dst)
    with zipfile.ZipFile(dst, 'a') as z:
        z.comment += b' ' * (size - os.path.getsize(src))
    os.utime(dst, (1700000000, 1700000000))
    assert os.path.getsize(dst) == size
PY
launch
xdotool key --delay 150 ctrl+Home ctrl+c
sleep 0.5
timeout 3 xclip -selection clipboard -o | grep -F '御 請 求 書'
enter_value UnsavedInvoice
# Switch the disk file during editing, then try to save and restart.
cp -p "$scratch/external.xlsx" "$book"
python3 - "$book" "$XDG_STATE_HOME/wxele/session.json" <<'PY'
import hashlib, json, os, sys
with open(sys.argv[2], encoding="utf-8") as f:
    doc = json.load(f)["docs"][0]
st = os.stat(sys.argv[1])
assert doc["source_stamp"] == [st.st_size, st.st_mtime_ns]
with open(sys.argv[1], 'rb') as f:
    assert bytes(doc["source_sha256"]) != hashlib.sha256(f.read()).digest()
PY
xdotool key ctrl+s
sleep 1
cmp "$scratch/external.xlsx" "$book"
crash
launch
xdotool getwindowname "$window" | grep -F '復旧版'
xdotool key ctrl+s
sleep 0.8
cmp "$book" "$scratch/external.xlsx"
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
cmp "$book" "$scratch/external.xlsx"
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
# Deny snapshot replacement without touching the original session contents.
state_dir="$XDG_STATE_HOME/wxele"
session="$state_dir/session.json"
cp "$session" "$scratch/last-good.json"
if (( EUID == 0 )); then
    mv "$state_dir" "$scratch/held"
    touch "$state_dir"
else
    chmod u-w "$state_dir"
fi
printf 'ThirdItem' | xclip -selection clipboard -i
sleep 0.3
xdotool key --delay 150 ctrl+shift+v
sleep 0.8
xdotool getwindowname "$window" | grep -F '自動復旧の保存失敗'
# Another successful command must not clear the warning.
xdotool key --delay 150 ctrl+c Down
sleep 0.5
timeout 3 xclip -selection clipboard -o | grep -F ThirdItem
xdotool getwindowname "$window" | grep -F '自動復旧の保存失敗'
if (( EUID == 0 )); then
    unlink "$state_dir"
    mv "$scratch/held" "$state_dir"
else
    chmod u+w "$state_dir"
fi
cmp "$session" "$scratch/last-good.json"
enter_value FourthItem
grep -q ThirdItem "$session"
if [[ $(xdotool getwindowname "$window") == *自動復旧の保存失敗* ]]; then
    echo "Warning remained after successful snapshot" >&2
    exit 1
fi
crash
launch
xdotool key --delay 150 ctrl+Home Down Down ctrl+c
sleep 0.5
timeout 3 xclip -selection clipboard -o | grep -F ThirdItem
echo "Snapshot failure preserved the previous copy and the next snapshot recovered pending edits."
echo "Recovered edits in both existing and untitled workbooks."
ISOLATED
