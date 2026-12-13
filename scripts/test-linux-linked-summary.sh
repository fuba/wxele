#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
export BOOK_EXT=${2:-xlsx}
[[ $BOOK_EXT == xls || $BOOK_EXT == xlsx ]] || exit 2
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.$BOOK_EXT"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
launch() {
    "$binary" --open "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 720
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
printf '商品,地域,金額\n鉛筆,東京,100\n鉛筆,大阪,900\n手帳,東京,200\n' >"$scratch/source.csv"
for n in {01..60}; do
    printf '鳥取営業所向け年間保守サービス契約（機器の定期点検と夜間緊急対応を含む）%s,鳥取,12345\n' "$n"
done >>"$scratch/source.csv"
book="$scratch/book.$BOOK_EXT"
launch "$scratch/source.csv" --ribbon データ
keys ctrl+Home
xdotool mousemove --window "$window" 999 61 sleep 0.2 click 1 sleep 0.6
xdotool mousemove --window "$window" 948 61 sleep 0.2 click 1 sleep 0.8
keys ctrl+Page_Up ctrl+Home Down Right Right 5 0 Return
save_changed_workbook "$book"
stop
"$binary" --inspect "$book" >"$scratch/result.json"
python3 - "$scratch/result.json" <<'PY'
import json, sys
source, summary = json.load(open(sys.argv[1]))["content"]["Sheets"]
assert source["cells"]["C2"]["value"] == "50"
cells = summary["cells"]
for row, key, expected in [(2, "手帳", "200"), (3, "鉛筆", "950")]:
    assert cells[f"A{row}"]["display"] == key
    cell = cells[f"B{row}"]
    assert "SUMIF" in cell["input"] and cell["value"] == expected, cell
assert summary["print"]["repeat_rows"] == "1:1"
assert summary["print"]["fit_width"]
assert cells["A4"]["style"]["wrap"]
for n in range(1, 61):
    row = str(n + 3)
    assert summary["heights"][row] > 20, row
    assert cells["A" + row]["display"].endswith(f"{n:02}"), row
    assert cells["B" + row]["value"] == "12345", row
print("Linked totals updated and saved.")
PY
"$binary" --export-print "$book" "$scratch/report.pdf" --sheet 集計 | grep -E '^([2-9]|[1-9][0-9]+) pages,'
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
if [[ ${3:-} == refresh ]]; then
    launch "$book" --ribbon データ
    keys ctrl+Home ctrl+Down Down
    printf '付箋\t東京\t300\n鉛筆\t京都\t80' | xclip -selection clipboard -silent 2>"$scratch/paste.log"
    keys ctrl+v Escape ctrl+Home
    # XLSX shows the extra table command after reopening.
    summary_x=999
    if [[ $BOOK_EXT == xlsx ]]; then summary_x=1118; fi
    xdotool mousemove --window "$window" "$summary_x" 61 sleep 0.2 click 1 sleep 0.6
    xdotool mousemove --window "$window" 1025 61 sleep 0.2 click 1 sleep 0.8
    save_changed_workbook "$book"
    stop
    "$binary" --inspect "$book" >"$scratch/updated.json"
    python3 - "$scratch/updated.json" <<'PYTHON'
import json, sys
source, report = json.load(open(sys.argv[1]))["content"]["Sheets"]
cells = report["cells"]
assert source["cells"]["A65"]["display"] == "付箋"
assert source["cells"]["C66"]["value"] == "80"
for row, label, amount in [(2, "手帳", "200"), (3, "鉛筆", "1030"), (64, "付箋", "300")]:
    assert cells[f"A{row}"]["display"] == label
    total = cells[f"B{row}"]
    assert total["value"] == amount and "$C$66" in total["input"], (row, total["input"], total["value"])
print("Reopened report extended without shifting existing totals.")
PYTHON
    if [[ -n ${WXELE_REFRESHED_COPY:-} ]]; then
        (set -C; cat "$book" >"$WXELE_REFRESHED_COPY")
    fi
fi
ISOLATED
