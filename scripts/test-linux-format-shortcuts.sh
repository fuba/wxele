#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
select_range() {
    xdotool mousemove --window "$window" 63 111 click 1
    sleep 0.3
    xdotool key ctrl+a
    xdotool type --delay 85 "$1"
    xdotool key Return
    sleep 0.5
}
for ext in xlsx xls; do
    book="$scratch/book.$ext"
    cp "examples/見積書.$ext" "$book"
    "$binary" --inspect "$book" >"$scratch/original.json"
    "$binary" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 800
    sleep 1
    digit=0
    for range in E13:F13 C13 E14 E15 C14 C15; do
        select_range "$range"
        digit=$((digit+1))
        xdotool key --delay 180 "ctrl+shift+$digit"
        sleep 0.4
    done
    save_changed_workbook "$book"
    "$binary" --inspect "$book" >"$scratch/saved.json"
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
    app=
    python3 - "$scratch" "$ext" <<'PY'
import json, pathlib, sys
def cells(stage):
    return json.loads((pathlib.Path(sys.argv[1]) / (stage+'.json')).read_text())['content']['Sheets'][0]['cells']
before, after = cells('original'), cells('saved')
for addr, code in zip(('E13','F13','C13','E14','E15','C14','C15'),
                      ('#,##0.00', '#,##0.00', 'hh:mm:ss', 'yyyy/mm/dd', '[$¥-411]#,##0', '0%', '##0.0E+0')):
    cell = after[addr]
    print(sys.argv[2], addr, cell['style']['number_format'], cell['display'])
    assert cell['style']['number_format'] == code, addr
    assert cell['display'] != before[addr]['display'], addr
    for field in ('input','value'):
        assert cell[field] == before[addr][field], (addr, field)
for addr, expected in {
    'E13': '30,000.00', 'F13': '30,000.00', 'C13': '00:00:00',
    'E14': '1941/01/24', 'E15': '¥80', 'C14': '400%', 'C15': '500.0E+0',
}.items():
    assert after[addr]['display'] == expected, (addr, expected)
assert after['F13']['input'].startswith('=')
assert after['F14']['display'] == before['F14']['display']
PY
done
ISOLATED
