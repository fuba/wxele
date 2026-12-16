#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
src=research/compatibility-fixtures/apache-poi
name=ExcelPivotTableSample.xlsx
expected=$(awk -v f="$name" '$2==f {print tolower($4)}' "$src/README.md")
echo "$expected  $src/$name" | sha256sum -c -
out=${2:-$scratch}
mkdir -p "$out"
book=$out/pivots.xlsx
test ! -e "$book" && test ! -L "$book" || exit 1
if [[ ${3:-} == spill ]]; then
    python3 -B scripts/pivot_spill.py create "$src/$name" "$book"
else
    cp "$src/$name" "$book"
fi
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
"$binary" --open "$book" --ribbon ホーム &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.35
}
select_cell() {
    click 63 167
    xdotool key ctrl+a
    xdotool type --delay 100 "$1"
    xdotool key Return
    sleep 0.4
    xdotool key ctrl+c
    sleep 0.4
    value=$(timeout 3 xclip -selection clipboard -o)
    echo "$1 expected $2, copied $value"
    test "$value" = "$2"
}
click 195 930
if [[ ${3:-} == spill ]]; then
    for rows in 5 4; do
        # Navigate back from N2 after Enter, including after refreshing the pivot.
        xdotool key --delay 140 ctrl+Home
        xdotool key --delay 100 --repeat 13 Right
        xdotool key --delay 140 "$rows" Return
        sleep .5
        xdotool key --delay 140 ctrl+shift+F5
        sleep .8
        xdotool key ctrl+s sleep 1
        "$binary" --export-print "$book" "$out/pivot-$rows.pdf" --sheet Tabelle2
        python3 -B scripts/pivot_spill.py check "$book" "$rows"
    done
    exit 0
fi
select_cell B2 1
xdotool key --delay 130 7 7 Return
sleep 0.5
select_cell F2 11
xdotool key --delay 130 8 8 Return
sleep 0.5
xdotool key --delay 140 ctrl+shift+F5
sleep 0.8
xdotool key ctrl+s
sleep 1
verify() {
    "$binary" --inspect "$book" >"$scratch/doc.json"
    python3 - "$book" "$scratch/doc.json" "$1" "$2" <<'CHECK'
import json, sys, zipfile, xml.etree.ElementTree as ET
with open(sys.argv[2], encoding="utf8") as src:
    sheets = json.load(src)["content"]["Sheets"]
x, y = map(int, sys.argv[3:])
for i, cell, expected in [(0,"B2",x), (0,"F2",y), (1,"D7",x+3), (2,"B6",y+33)]:
    value = sheets[i]["cells"][cell]["value"]
    print(sheets[i]["name"], cell, value)
    assert float(value) == expected
with zipfile.ZipFile(sys.argv[1]) as book:
    for i, expected in [(1,x),(2,y)]:
        rows = ET.fromstring(book.read(f"xl/pivotCache/pivotCacheRecords{i}.xml"))
        assert float(rows[0][1].get("v")) == expected
CHECK
}
verify 77 88
# Change only the first source and refresh the selected pivot.
select_cell B2 77
xdotool key --delay 130 5 5 Return
sleep 0.5
xdotool key ctrl+Page_Down
sleep 0.6
select_cell D7 80
xdotool key --delay 140 shift+F5
sleep 0.6
xdotool key ctrl+s
sleep 1
verify 55 88
ISOLATED
