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
    book="$scratch/visible.$ext"
    cp "examples/見積書.$ext" "$book"
    "$binary" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 800
    sleep 1
    select_range B13:C14
    xdotool key --delay 250 ctrl+9 ctrl+0
    sleep .6
    select_range A12:F15
    xdotool key --delay 250 shift+F10 End Up Up Up Return
    sleep .6
    timeout 3 xclip -selection clipboard -o >"$scratch/copied"
    python3 - "$scratch/copied" <<'PY'
import pathlib, sys
text = pathlib.Path(sys.argv[1]).read_text()
assert text == "No.\t単位\t単価\t金額\n3\t部\t80\t40,000", repr(text)
PY
    select_range H17
    xdotool key ctrl+v
    sleep .8
    save_changed_workbook "$book"
    "$binary" --inspect "$book" >"$scratch/after.json"
    python3 - "$scratch/after.json" <<'PY'
import json, sys
s = json.load(open(sys.argv[1]))["content"]["Sheets"][0]
c = s["cells"]
assert [c[f"{col}17"]["value"] for col in "HIJK"] == ["No.", "単位", "単価", "金額"]
assert [c[f"{col}18"]["value"] for col in "HIJK"] == ["3", "部", "80", "40000"]
assert c["K18"]["value_type"] == 1 and not c["K18"]["input"].startswith("=")
assert c["F15"]["input"].startswith("=") and c["F15"]["value"] == "40000"
assert c["C9"]["value"] == "143000"
PY
    # Copy two rows and two columns over the two hidden rows and columns.
    # H17:K18 contains the values captured above. J:K are price and amount.
    select_range J17:K18
    xdotool key ctrl+c
    sleep .5
    select_range A12:D15
    xdotool key --delay 250 shift+F10 End Up Up Up Up Return
    sleep .7
    save_changed_workbook "$book"
    "$binary" --inspect "$book" >"$scratch/internal.json"
    # Exercise external TSV and single-cell expansion through the same menu.
    printf '番号\t単位\n003\t冊' | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep .3
    select_range A12
    xdotool key --delay 250 shift+F10 End Up Up Up Up Return
    sleep .7
    save_changed_workbook "$book"
    "$binary" --inspect "$book" >"$scratch/external.json"
    python3 - "$scratch" <<'PY'
import json, pathlib, sys
def cells(name):
    return json.loads((pathlib.Path(sys.argv[1]) / (name+".json")).read_text())["content"]["Sheets"][0]["cells"]
original = cells("after")
targets = ("A12", "D12", "A15", "D15")
for name, expected in [("internal", ["単価", "金額", "80", "40000"]),
                       ("external", ["番号", "単位", "003", "冊"])]:
    result = cells(name)
    actual = [result[r]["value"] for r in targets]
    assert actual == expected, (name, actual)
    for ref, cell in original.items():
        if ref not in targets:
            assert cell["input"] == result[ref]["input"], (name, ref)
    assert result["C9"]["value"] == "143000"
PY
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
    app=
    echo "$ext visible copy, internal and external paste, and source formulas verified"
done
ISOLATED
