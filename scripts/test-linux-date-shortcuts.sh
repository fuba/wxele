#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia TZ=${2:-Asia/Tokyo}
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
for ext in xlsx xls; do
    book="$scratch/book.$ext"
    cp "examples/見積書.$ext" "$book"
    "$1" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 800
    sleep 1
    xdotool key --delay 70 ctrl+Home
    for i in {1..29}; do xdotool key --delay 70 Down; done
    sleep 0.4
    first=$(date +%s)
    xdotool key --delay 220 ctrl+semicolon Return ctrl+shift+semicolon Return ctrl+semicolon Escape
    sleep 0.5
    xdotool key Down
    for expr in '=DAY(TODAY())' '=HOUR(NOW())'; do
        xdotool type --delay 85 "$expr"
        xdotool key Return
        sleep 0.5
    done
    save_changed_workbook "$book"
    "$1" --inspect "$book" >"$scratch/saved.json"
    last=$(date +%s)
    python3 - "$scratch/saved.json" "$first" "$last" <<'PY'
import datetime, json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
times = [datetime.datetime.fromtimestamp(t) for t in range(int(sys.argv[2]), int(sys.argv[3])+1)]
for addr, fmt in [('A30','%Y/%m/%d'),('A31','%H:%M')]:
    cell = cells.get(addr, {})
    print(addr, cell.get('input'), cell.get('display'))
    assert cell.get('value_type') == 1 and not cell['input'].startswith('='), addr
    assert cell['display'] in {t.strftime(fmt) for t in times}, addr
assert not cells.get('A32',{}).get('input')
for addr, attr in [('A33', 'day'), ('A34', 'hour')]:
    cell = cells[addr]
    print(addr, cell['input'], cell['value'])
    assert cell['input'].startswith('=')
    assert float(cell['value']) in {getattr(t, attr) for t in times}, addr
PY
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
    app=
done
ISOLATED
