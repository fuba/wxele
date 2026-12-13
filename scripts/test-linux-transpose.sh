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
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
transpose() {
    xdotool mousemove --window "$window" 138 110
    sleep 0.3
    xdotool click 1
    sleep 0.8
}
printf '商品,数量,合計\n鉛筆,3,\n' >"$scratch/source.csv"
launch "$scratch/source.csv"
keys ctrl+Home Down Right Right
xdotool type --delay 150 '=2+3'
keys Return Up ctrl+b
keys ctrl+Home shift+Right shift+Right shift+Down ctrl+c
keys ctrl+Home Down Down Down Down
transpose
# A newer external table supersedes the internal range. Keep IDs and formulas literal.
keys ctrl+Home Down Down Down Down Right Right Right
printf '00123\t=1+1\t東京\n00045\t=2+3\t大阪' | xclip -selection clipboard -i
sleep 0.4
transpose
keys ctrl+z
book="$scratch/book.$BOOK_EXT"
save_changed_workbook "$book"
"$binary" --inspect "$book" >"$scratch/undo.json"
keys ctrl+y
save_changed_workbook "$book"
"$binary" --inspect "$book" >"$scratch/redo.json"
python3 - "$scratch" <<'PY'
import json, pathlib, sys
def read(name):
    path = pathlib.Path(sys.argv[1]) / (name + ".json")
    return json.loads(path.read_text(encoding="utf-8"))["content"]["Sheets"][0]["cells"]

undo, redo = read("undo"), read("redo")
for cells in (undo, redo):
    for key, value in {"A5":"商品", "B5":"鉛筆", "A6":"数量", "B6":"3", "A7":"合計"}.items():
        assert cells[key]["value"] == value, (key, cells[key]["value"])
    total = cells["B7"]
    assert total["input"] in ("=2+3", "=(2+3)") and total["value"] == "5" and total["style"]["bold"]
for key, value in {"D5":"00123", "E5":"00045", "D6":"=1+1", "E6":"=2+3", "D7":"東京", "E7":"大阪"}.items():
    assert not undo.get(key, {}).get("input"), key
    assert redo[key]["value_type"] == 2 and redo[key]["value"] == value, (key, redo[key])
PY
ISOLATED
