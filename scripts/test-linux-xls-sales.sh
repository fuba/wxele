#!/usr/bin/env bash
# Exercise the shipped workbook in a private X server, including the second save.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$(realpath "$1")
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/sales.xls"
cp "$(dirname "$binary")/examples/数式とUnicode.xls" "$book"
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
source scripts/linux-save-check.sh
launch() {
    "$binary" --portable-fonts --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
keys() {
    xdotool key --delay 140 "$@"
    sleep .3
}
formula() {
    printf '%s' "$1" | xclip -selection clipboard -in
    keys F2 ctrl+a ctrl+v
    keys Return
}
check() {
    "$binary" --portable-fonts --inspect "$book" > "$scratch/result.json"
    python3 - "$scratch/result.json" "$@" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1], encoding="utf8"))["content"]["Sheets"][0]["cells"]
for i, expected in enumerate(sys.argv[2:], 9):
    cell = cells[f"A{i}"]
    print(i, cell["input"], cell["display"])
    assert cell["input"].startswith("=") and float(cell["display"].replace(",", "")) == float(expected)
PY
}
launch
keys ctrl+Home Down Down Down Down Down Down Down Down
formula '=SUMPRODUCT((B2:B4>=3)*(C2:C4>=1000)*B2:B4*C2:C4)'
formula '=COUNTIFS(B2:B4,">=3")'
formula '=SUMIFS(C2:C4,B2:B4,">=3")'
formula '=IFS(A9>5000,2,A9>0,1,TRUE,0)'
formula '=IFERROR(SEARCH("東京","İ😀東京"),0)'
formula '=IFNA(IFS(A9>5000,9),7)'
save_changed_workbook "$book"
stop
check 3600 2 2000 1 3 7
launch
keys ctrl+Home Right Down Down Down 4 Return
save_changed_workbook "$book"
stop
check 13600 3 4500 2 3 9
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    cp -n "$book" "$WXELE_WORKFLOW_COPY"
fi
ISOLATED
