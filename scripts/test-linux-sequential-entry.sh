#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.xlsx"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
printf '商品,数量,金額\n鉛筆,2,300\n手帳,3,750\n' >"$scratch/input.csv"
"$binary" --open "$scratch/input.csv" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
xdotool key --delay 100 ctrl+Home Down Right shift+Right shift+Down
sleep 0.45
enter() {
    xdotool type --delay 90 "$1"
    sleep 0.25
    xdotool key "$2"
    sleep 0.45
}
# The active range B2:C3 contains existing quantities and amounts.
enter 11 Return         # B2 -> B3
enter 22 Return         # B3 -> C2
enter 33 Tab            # C2 -> B3
enter 44 shift+Tab      # B3 -> C2
enter 55 shift+Return   # C2 -> B3
enter 66 Tab            # B3 -> C3
enter 77 Return         # C3 -> B2
enter 88 shift+Return   # B2 -> C3
enter 99 Tab            # C3 -> B2
xdotool key Escape
sleep 0.4
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding='utf-8') as f:
    cells = json.load(f)['content']['Sheets'][0]['cells']
values = {k: v['value'] for k, v in cells.items() if v['input']}
print(values)
for key, expected in [('B2','88'),('C2','55'),('B3','66'),('C3','99')]:
    assert values[key] == expected, key
assert len(values) == 9
PY
ISOLATED
