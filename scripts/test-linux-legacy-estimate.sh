#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
source_book=${2:-examples/見積書.xls}
out=${3:-$scratch}
mkdir -p "$out"
book=$out/edited.xls
for file in edited.xls before.pdf after.pdf after.png; do
    test ! -e "$out/$file" && test ! -L "$out/$file" || exit 1
done
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
cp "$source_book" "$book"
"$binary" --inspect "$source_book" >"$scratch/before.json"
"$binary" --export-print "$source_book" "$out/before.pdf" | grep '^1 pages,'
"$binary" --open "$book" --ribbon ホーム &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool mousemove --window "$window" 63 167
sleep 0.2
xdotool click 1
sleep 0.3
xdotool key ctrl+a
xdotool type --delay 100 C14
xdotool key Return
sleep 0.4
xdotool key ctrl+c
sleep 0.4
test "$(timeout 3 xclip -selection clipboard -o)" = 4
xdotool key --delay 180 6 Return
sleep 0.5
xdotool key ctrl+s
for i in {1..40}; do
    sleep 0.15
    if ! cmp -s "$source_book" "$book"; then break; fi
done
if cmp -s "$source_book" "$book"; then
    echo 'XLS save timed out' >&2
    exit 1
fi
kill "$app"
wait "$app" || true
app=
"$binary" --inspect "$book" >"$scratch/after.json"
"$binary" --export-print "$book" "$out/after.pdf" | grep '^1 pages,'
"$binary" --render "$book" "$out/after.png" --print-layout
python3 - "$scratch/before.json" "$scratch/after.json" <<'CHECK'
import json, sys
def sheet(path):
    with open(path, encoding="utf-8") as src:
        return json.load(src)["content"]["Sheets"][0]
old, new = map(sheet, sys.argv[1:])
a, b = old["cells"], new["cells"]
for key, before, after in [("C14","4","6"),("F14","60000","90000"),("C9","143000","176000")]:
    print(key, a[key]["value"], b[key]["value"])
    assert (a[key]["value"], b[key]["value"]) == (before, after)
assert new["print"]["range"] == "A1:F29"
assert new["print"]["paper"] == "A4"
assert old["print"] == new["print"]
for field in ("merges", "widths", "heights", "hidden_rows", "hidden_columns",
              "default_row_height", "default_column_width"):
    assert old[field] == new[field], field
assert a.keys() == b.keys()
for key in a:
    if key != "C14":
        assert a[key]["input"] == b[key]["input"], key
    assert a[key]["style"] == b[key]["style"], key
print("All cell styles, formulas, merges and print settings retained.")
CHECK
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
