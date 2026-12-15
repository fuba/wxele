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
snapshot() {
    "$binary" --inspect "$book" >"$scratch/$1.json"
    "$binary" --export-print "$book" "$scratch/$1.pdf"
}
for mode in xlsx xls rows columns; do
    ext=xlsx
    if [[ $mode == xls ]]; then ext=xls; fi
    book="$scratch/$mode.$ext"
    if [[ $mode == rows || $mode == columns ]]; then
        python3 -B - "$book" "$mode" <<'PY'
import sys, zipfile
flag = b'formatRows="0"' if sys.argv[2] == 'rows' else b'formatColumns="false"'
with zipfile.ZipFile("examples/見積書.xlsx") as source, zipfile.ZipFile(sys.argv[1], "w") as target:
    for name in source.namelist():
        data = source.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            assert b"sheetProtection" not in data and data.count(b"</sheetData>") == 1
            data = data.replace(b"</sheetData>", b'</sheetData><sheetProtection sheet="1" ' + flag + b'/>')
        target.writestr(name, data)
PY
    else
        cp "examples/見積書.$ext" "$book"
    fi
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
    python3 -B - "$scratch" "$mode" <<'PY'
import json, pathlib, runpy, sys
root = pathlib.Path(sys.argv[1])
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
for stage in ['original', 'hidden', 'restored']:
    sheet = json.loads((root / (stage+'.json')).read_text())['content']['Sheets'][0]
    print(sys.argv[2], stage, sheet['hidden_rows'], sheet['hidden_columns'])
    hidden = stage == 'hidden'
    hide_rows = hidden and sys.argv[2] != 'columns'
    hide_columns = hidden and sys.argv[2] != 'rows'
    assert sheet['hidden_rows'] == ([13,14] if hide_rows else [])
    assert sheet['hidden_columns'] == ([2,3] if hide_columns else [])
    values = {a:(c['input'], c['value']) for a,c in sheet['cells'].items() if c['input']}
    pdf = list(commands(root / (stage+'.pdf')))
    text = ''.join(x for x in pdf if isinstance(x,str))
    if not hidden or hide_rows:
        assert ('企画・構成' in text) == (not hidden), text
    if stage == 'original':
        initial, printed = values, pdf
    else:
        assert values == initial, [k for k in values if values[k] != initial.get(k)]
        if hidden:
            assert pdf != printed, 'Hiding dimensions did not change the print layout'
        else:
            assert pdf == printed, 'Restored print layout differs'
PY
done
ISOLATED
