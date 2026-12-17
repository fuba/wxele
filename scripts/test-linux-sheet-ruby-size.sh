#!/usr/bin/env bash
set -euo pipefail

# With no external workbook, exercise contiguous and disjoint selections.
if (( $# == 1 )); then
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    python3 - "$scratch/readings.xlsx" <<'PY'
import sys, zipfile
rows = "".join(f'''<row r="{r}" ht="36" customHeight="1"><c r="A{r}" t="inlineStr" ph="1"><is>
<t>{name}</t><rPh sb="0" eb="2"><t>{reading}</t></rPh>
<phoneticPr fontId="0" type="Hiragana" alignment="center"/>
</is></c></row>''' for r, name, reading in [(1, "山田", "やまだ"), (2, "花子", "はなこ"), (3, "鈴木", "すずき")])
sheet = f"""<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData>{rows}</sheetData></worksheet>"""
with zipfile.ZipFile("examples/売上集計.xlsx") as source, zipfile.ZipFile(sys.argv[1], "w") as dest:
    for name in source.namelist():
        dest.writestr(name, sheet if name == "xl/worksheets/wxele-sheet1.xml" else source.read(name))
PY
    for layout in wide narrow narrow125 narrow150; do
        bash "$0" "$1" "$scratch/readings.xlsx" "$layout" disjoint >"$scratch/result.json"
        python3 - "$scratch/result.json" "$layout" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as result:
    snapshots = json.load(result)
sizes = []
for doc in snapshots:
    cells = doc["content"]["Sheets"][0]["cells"]
    pair = [cells["A1"], cells["A2"], cells["A3"]]
    assert [cell["phonetic_text"] for cell in pair] == ["やまだ", "はなこ", "すずき"]
    sizes.append([cell["phonetic_font"]["size"] for cell in pair])
assert sizes == [[11, 4.5, 11], [3.5, 3.5, 11], [11, 4.5, 11], [4, 4.5, 4], [11, 4.5, 11]], (sys.argv[2], sizes)
print(sys.argv[2], sizes)
PY
    done
    exit 0
fi

# Keep simulated input and clipboard operations on a dedicated X server.
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    # Some versions of xvfb-run combine stdout and stderr.
    exec xvfb-run --auto-servernum --server-args='-screen 0 1600x1000x24 -nolisten tcp' \
        bash -c 'exec 2>&3 3>&-; source "$1" "${@:2}"' wxele-gui-test "$0" "$@" 3>&2
fi

binary=$1
sample=$2
case "${3:-wide}" in
    wide) width=1460; height=940; ruby_x=1125; scale=100 ;;
    narrow) width=960; height=600; ruby_x=875; scale=100 ;;
    narrow125) width=960; height=600; ruby_x=875; scale=125 ;;
    narrow150) width=960; height=600; ruby_x=875; scale=150 ;;
    *) exit 2 ;;
esac
export WINIT_X11_SCALE_FACTOR="$((scale / 100)).$((scale % 100))"
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config"
export XDG_STATE_HOME="$scratch/state"
export ICED_BACKEND=tiny-skia
unset WAYLAND_DISPLAY
book="$scratch/ruby-size.${sample##*.}"
cp -- "$sample" "$book"

"$binary" --open "$book" --ribbon 'ホーム' >&2 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15s xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" "$((width * scale / 100))" "$((height * scale / 100))"
sleep 1.5

move_pointer() {
    xdotool mousemove --window "$window" "$(($1 * scale / 100))" "$(($2 * scale / 100))"
    sleep 0.2
}

focus_ruby_size() {
    move_pointer "$ruby_x" 100
    xdotool click 1
}

set_ruby_size() {
    focus_ruby_size
    xdotool key ctrl+a
    xdotool type --clearmodifiers "$1"
    xdotool key Return
    sleep 0.4
}

save_and_inspect() {
    xdotool key ctrl+s
    sleep 0.8
    "$binary" --inspect "$book"
}

# Short windows start in one-row mode. Open the two-row size controls.
if ((height <= 900)); then
    move_pointer 885 17
    xdotool click 1
    sleep .5
fi
# Select the second fixture row.
move_pointer 100 286
xdotool click 1
sleep 0.4
set_ruby_size 4.5
printf '['
save_and_inspect

move_pointer 100 237
xdotool mousedown 1
move_pointer 100 286
xdotool mouseup 1
sleep 0.4
set_ruby_size 3.5
printf ','
save_and_inspect

xdotool key ctrl+z
sleep 0.4
# Enter on the mixed selection without editing must preserve both sizes.
focus_ruby_size
xdotool key Return
sleep 0.4
printf ','
save_and_inspect
if [[ ${4:-} == disjoint ]]; then
    move_pointer 100 237
    xdotool click 1 sleep .45 keydown ctrl sleep .25
    move_pointer 100 334
    xdotool click 1 sleep .4 keyup ctrl
    set_ruby_size 4
    printf ','
    save_and_inspect
    "$binary" --export-print "$book" "$scratch/disjoint.pdf" >&2
    python3 -B - "$scratch/disjoint.pdf" <<'PY' >&2
import pathlib, runpy, sys
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
readings = {}
for op in commands(pathlib.Path(sys.argv[1])):
    if isinstance(op, bytes) and op.endswith(b" Tf"):
        size = float(op.split()[0])
    elif isinstance(op, str):
        readings[size] = readings.get(size, "") + op
print("Printed readings", readings)
assert "やまだ" in readings[4] and "すずき" in readings[4] and "はなこ" in readings[4.5]
PY
    xdotool key ctrl+z sleep .4
    printf ','
    save_and_inspect
fi
printf ']\n'
