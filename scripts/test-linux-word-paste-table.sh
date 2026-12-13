#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
pids=()
cleanup() {
    for pid in "${pids[@]}"; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    rm -rf -- "$scratch"
}
trap cleanup EXIT
launch() {
    XDG_STATE_HOME="$scratch/$2" "$binary" --open "$1" --ribbon "$2" &
    app=$!
    pids+=("$app")
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
printf '品名,個数,合計\n鉛筆,3,\n' >"$scratch/table.csv"
launch "$scratch/table.csv" ホーム
xdotool key --delay 160 ctrl+Home Down Right Right
xdotool type --delay 160 '=B2*120'
xdotool key --delay 160 Return ctrl+Home shift+Right shift+Right shift+Down ctrl+c
sleep 0.6
timeout 3 xclip -selection clipboard -o | grep -F '360'
book="$scratch/report.docx"
cp examples/案内状.docx "$book"
launch "$book" 挿入
xdotool mousemove --window "$window" 375 82 sleep 0.3 click 1 sleep 0.8
xdotool key --delay 250 ctrl+z ctrl+y
sleep 0.6
save_changed_workbook "$book"
"$binary" --export-print "$book" "$scratch/report.pdf"
python3 - "$book" "$scratch/report.pdf" <<'PY'
from pathlib import Path
import runpy, sys, zipfile
import xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as doc:
    root = ET.fromstring(doc.read("word/document.xml"))
table = root.find("{*}body/{*}tbl")
assert table is not None
rows = [["".join(t.text or "" for t in cell.iterfind(".//{*}t")) for cell in row.findall("{*}tc")]
        for row in table.findall("{*}tr")]
assert rows == [["品名","個数","合計"], ["鉛筆","3","360"]], rows
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
text = "".join(v for v in commands(Path(sys.argv[2])) if isinstance(v, str))
for label in ["2027年1月18日", "品名", "鉛筆", "360", "お取引先各位"]:
    assert label in text, (label, text)
print("Spreadsheet selection, formula result, DOCX table and printed text verified.")
PY
ISOLATED
