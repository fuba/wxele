#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
export XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
duplicate_and_edit() {
    "$binary" --open "$book" --ribbon 挿入 &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 840
    sleep 1
    xdotool mousemove --window "$window" 200 65 click 1
    sleep 1
    xdotool mousemove --window "$window" 63 167
    sleep 0.2
    xdotool click 1
    sleep 0.3
    xdotool key ctrl+a
    xdotool type --delay 100 "$1"
    xdotool key Return
    sleep 0.4
    xdotool key ctrl+c
    sleep 0.4
    test "$(timeout 3 xclip -selection clipboard -o | tr -d ,)" = "$2"
    xdotool key --delay 180 6 Return
    sleep 0.5
    xdotool key ctrl+s
    for i in {1..40}; do
        sleep 0.15
        if ! cmp -s "$source_book" "$book"; then break; fi
    done
    if cmp -s "$source_book" "$book"; then
        echo 'Sheet copy save timed out' >&2
        exit 1
    fi
    kill "$app"
    wait "$app" || true
    app=
}
for ext in xlsx xls; do
    export XDG_STATE_HOME="$scratch/state-$ext"
    source_book="examples/見積書.$ext"
    book="$scratch/copy.$ext"
    cp "$source_book" "$book"
    duplicate_and_edit C14 4
    "$binary" --inspect "$book" >"$scratch/after.json"
    "$binary" --export-print "$book" "$scratch/$ext.pdf" | grep "^2 pages,"
    python3 - "$scratch/after.json" <<'CHECK'
import json, sys
sheets = json.load(open(sys.argv[1],encoding="utf-8"))["content"]["Sheets"]
assert len(sheets) == 2, [s["name"] for s in sheets]
old, new = sheets
assert new["name"] == old["name"] + " (2)"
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
done
export XDG_STATE_HOME="$scratch/state-chart"
book="$scratch/monthly.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
with zipfile.ZipFile("examples/売上月報.xlsx") as src, zipfile.ZipFile(sys.argv[1],"w") as dest:
    for path in src.namelist():
        data = src.read(path)
        if path == "xl/workbook.xml":
            data = data.replace(b"<sheets>", b'<bookViews><workbookView activeTab="1"/></bookViews><sheets>')
        dest.writestr(path,data)
PY
source_book="$scratch/monthly-before.xlsx"
cp "$book" "$source_book"
duplicate_and_edit B2 10000
"$binary" --inspect "$book" >"$scratch/monthly.json"
python3 - "$scratch/monthly.json" "$book" <<'PY'
import json,sys,zipfile,xml.etree.ElementTree as ET
sheets=json.load(open(sys.argv[1]))["content"]["Sheets"]
print([s["name"] for s in sheets])
assert [s["name"] for s in sheets] == ["明細","月報","月報 (2)"]
assert [s["cells"]["B2"]["value"] for s in sheets[1:]] == ["10000","6"]
charts={}
with zipfile.ZipFile(sys.argv[2]) as archive:
    for path in archive.namelist():
        if path.startswith("xl/charts/") and path.endswith(".xml"):
            series=ET.fromstring(archive.read(path)).find(".//{*}ser")
            ref=series.find(".//{*}val//{*}f").text
            charts[ref]=float(series.find(".//{*}val//{*}v").text)
print(charts)
assert charts == {"'月報'!$B$2:$B$4":10000, "'月報 (2)'!$B$2:$B$4":6}
PY
ISOLATED
