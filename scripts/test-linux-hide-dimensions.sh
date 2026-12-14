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
    xdotool mousemove --window "$window" 63 167 click 1
    sleep 0.3
    xdotool key ctrl+a
    xdotool type --delay 85 "$1"
    xdotool key Return
    sleep 0.5
}
snapshot() {
    "$binary" --inspect "$book" >"$scratch/$1.json"
    "$binary" --export-print "$book" "$scratch/$1.pdf"
}
for ext in xlsx xls; do
    book="$scratch/book.$ext"
    cp "examples/見積書.$ext" "$book"
    snapshot original
    "$binary" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 800
    sleep 1
    select_range B13:C14
    xdotool key --delay 250 ctrl+9 ctrl+0
    sleep 0.5
    save_changed_workbook "$book"
    snapshot hidden
    select_range A12:D15
    xdotool key --delay 250 ctrl+shift+9 ctrl+shift+0
    sleep 0.5
    save_changed_workbook "$book"
    snapshot restored
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
    app=
    python3 -B - "$scratch" "$ext" <<'PY'
import json, pathlib, runpy, sys
root = pathlib.Path(sys.argv[1])
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
for stage in ['original', 'hidden', 'restored']:
    sheet = json.loads((root / (stage+'.json')).read_text())['content']['Sheets'][0]
    print(sys.argv[2], stage, sheet['hidden_rows'], sheet['hidden_columns'])
    hidden = stage == 'hidden'
    assert sheet['hidden_rows'] == ([13,14] if hidden else [])
    assert sheet['hidden_columns'] == ([2,3] if hidden else [])
    values = {a:(c['input'], c['value']) for a,c in sheet['cells'].items() if c['input']}
    pdf = list(commands(root / (stage+'.pdf')))
    text = ''.join(x for x in pdf if isinstance(x,str))
    assert ('企画・構成' in text) == (not hidden), text
    if stage == 'original':
        initial, printed = values, pdf
    else:
        assert values == initial, [k for k in values if values[k] != initial.get(k)]
        if not hidden:
            assert pdf == printed, 'Restored print layout differs'
PY
done
ISOLATED
