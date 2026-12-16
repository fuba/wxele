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
windows=${2:-}
fonts=()
if [[ -n $windows ]]; then fonts=(--portable-fonts); fi
select_range() {
    xdotool mousemove --window "$window" 63 111 click 1
    sleep 0.3
    xdotool key ctrl+a
    xdotool type --delay 85 "$1"
    xdotool key Return
    sleep 0.5
}
for ext in xlsx xls; do
    book="$scratch/quote.$ext"
    cp "examples/見積書.$ext" "$book"
    "$binary" --inspect "$book" >"$scratch/before.json"
    "$binary" "${fonts[@]}" --open "$book" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 800
    sleep 1
    select_range A3:F7
    xdotool type --delay 90 '=A13*2'
    sleep .4
    xdotool key ctrl+Return
    sleep .7
    save_changed_workbook "$book"
    "$binary" --inspect "$book" >"$scratch/changed.json"
    "$binary" "${fonts[@]}" --export-print "$book" "$scratch/quote.pdf" | grep '^1 pages,'
    if [[ -n $windows ]]; then
        # Each desktop edited its own copy. Also check cross-platform reopen
        # so differences in serialization cannot be masked by the local reader.
        win="$windows/merged-formula-$ext"
        "$binary" --portable-fonts --export-print "$win/estimate.$ext" "$scratch/reopened.pdf"
        python3 -B - "$win/estimate.pdf" "$scratch/quote.pdf" "$scratch/reopened.pdf" <<'PY'
import pathlib, runpy, sys
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
windows, own, reopened = [list(commands(pathlib.Path(p))) for p in sys.argv[1:]]
if not windows or windows != own or windows != reopened:
    raise SystemExit(f"PDF command mismatch for {sys.argv[1]}")
print(f"{len(windows)} PDF commands match for independent edits and cross-platform reopen")
PY
    fi
    xdotool key ctrl+z
    sleep .6
    save_changed_workbook "$book"
    "$binary" --inspect "$book" >"$scratch/undo.json"
    python3 - "$scratch" "$ext" <<'PY'
import json, pathlib, sys
def sheet(name):
    return json.loads((pathlib.Path(sys.argv[1]) / (name+".json")).read_text())["content"]["Sheets"][0]
before, edited, restored = map(sheet, ("before", "changed", "undo"))
anchors = {f"{col}{row}" for col in "AE" for row in range(3, 8)}
if sys.argv[2] == "xlsx":
    anchors.add("C4")
for addr in anchors:
    ref = addr[0] + str(int(addr[1:]) + 10)
    formula = edited["cells"][addr]["input"]
    assert formula in (f"={ref}*2", f"=({ref}*2)"), (addr, formula)
assert edited["cells"]["A3"]["value"] == "2"
assert edited["cells"]["E4"]["value"] == "30000"
def contents(s):
    return {addr: cell["input"] for addr, cell in s["cells"].items() if cell["input"]}
for s in (edited, restored):
    assert sorted(s["merges"]) == sorted(before["merges"])
    assert s["cells"]["C9"]["value"] == "143000"
    expected = contents(before)
    if s is edited:
        expected.update({addr: s["cells"][addr]["input"] for addr in anchors})
    assert contents(s) == expected
    for addr in anchors:
        if addr in before["cells"]:
            assert s["cells"][addr]["style"] == before["cells"][addr]["style"], addr
print(sys.argv[2], len(anchors), "merged fields, translated formulas and one-step undo verified")
PY
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
    app=
done
ISOLATED
