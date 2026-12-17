#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
source_app=
trap 'if [[ -n "$source_app" ]]; then kill "$source_app" 2>/dev/null || true; wait "$source_app" || true; fi; if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
# Optional third argument: a new directory for cross-platform replay.
replay=${3:-}
if [[ -n $replay ]]; then mkdir -- "$replay"; fi
book="$scratch/saved-result.xlsx"
python3 - "$book" "${2:-}" <<'PY'
import sys, zipfile
s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
rels = "http://schemas.openxmlformats.org/package/2006/relationships"
with zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as z:
    z.writestr('[Content_Types].xml', '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
    <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>''')
    z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
    z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
    z.writestr('xl/workbook.xml', f'''<workbook xmlns="{s}" xmlns:r="{r}">
        <sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets>
        <definedNames>
          <definedName name="合計">帳票!$A$3</definedName>
          <definedName name="税率１" localSheetId="0" hidden="1">帳票!$B$3</definedName>
          <definedName name="税率1">帳票!$C$3</definedName>
        </definedNames></workbook>''')
    extra = "" if sys.argv[2] not in ("corners", "visible", "visible-formulas", "visible-full") else """
        <row r="4"><c r="A4"><v>777</v></c><c r="C4"><v>888</v></c></row>
        <row r="5"><c r="A5"><v>23</v></c><c r="B5"><v>999</v></c><c r="C5"><f>A5*2</f><v>46</v></c></row>"""
    cols = ""
    if sys.argv[2] in ("visible", "visible-formulas", "visible-full"):
        cols = '<cols><col min="2" max="2" width="10" hidden="1"/></cols>'
        extra = extra.replace('<row r="4">', '<row r="4" hidden="1">')
    if sys.argv[2] in ("visible-formulas", "visible-full"):
        cols = cols.replace('</cols>', '<col min="5" max="5" width="10" hidden="1"/></cols>')
        extra = extra.replace('</row>', '<c r="D4"><v>123</v></c></row>', 1)
        extra = extra.replace('</f><v>46</v></c>', '</f><v>46</v></c><c r="E5"><v>456</v></c>')
    z.writestr('xl/worksheets/sheet1.xml', f'''<worksheet xmlns="{s}">{cols}<sheetData>
        <row r="3"><c r="A3"><v>100</v></c><c r="B3"><v>8</v></c><c r="C3"><v>10</v></c></row>
        {extra}</sheetData></worksheet>''')
PY
"$1" --open "$book" --ribbon データ &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 960 600
sleep 1
if [[ ${2:-} == visible-formulas || ${2:-} == visible-full ]]; then
    if [[ -n $replay ]]; then cp -- "$book" "$replay/source.xlsx"; fi
    # A3:C5 and D3:F5 both omit their middle column and row.
    if [[ ${WXELE_OTHER_PROCESS:-0} == 1 ]]; then
        cp "$book" "$scratch/source.xlsx"
        XDG_CONFIG_HOME="$scratch/other-config" XDG_STATE_HOME="$scratch/other-state" \
            "$1" --open "$scratch/source.xlsx" &
        source_app=$!
        source_window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$source_app")
        xdotool windowfocus --sync "$source_window"
        sleep 1
    fi
    xdotool key --delay 180 ctrl+Home Down Down shift+Right shift+Down alt+semicolon
    xdotool sleep .4 key ctrl+b sleep .5 key ctrl+c sleep .6
    if [[ -n $source_app ]]; then
        xdotool windowfocus --sync "$window"
        sleep .5
    fi
    xdotool key --delay 180 ctrl+Home Right Right Down Down shift+Right shift+Down alt+semicolon
    if [[ $2 == visible-full ]]; then
        xdotool sleep .5 key ctrl+v
    else
        xdotool sleep .5 key --delay 250 ctrl+alt+v Home Down Down Return
    fi
    xdotool sleep .8 key ctrl+s sleep 1
    "$1" --inspect "$book" > "$scratch/formulas"
    if [[ -n $replay ]]; then
        cp -- "$book" "$replay/result.xlsx"
        "$1" --portable-fonts --export-print "$book" "$replay/result.pdf" --locale ja-JP
    fi
    xdotool key ctrl+z sleep .6 key ctrl+s sleep 1
    "$1" --inspect "$book" > "$scratch/undo"
    python3 - "$scratch" "$2" "${WXELE_OTHER_PROCESS:-0}" <<'PY'
import json, sys
def cells(stage):
    return json.load(open(sys.argv[1] + "/" + stage))["content"]["Sheets"][0]["cells"]
def inputs(stage):
    return {k:c["input"] for k,c in cells(stage).items() if c["input"]}
original = dict(A3="100", B3="8", C3="10", A4="777", C4="888", D4="123",
                A5="23", B5="999", C5="=A5*2", E5="456")
print(inputs("formulas"))
# A separate process receives the formatted result, not the live expression.
expected = "46" if sys.argv[3] == "1" else "=D5*2"
assert inputs("formulas") == dict(original, D3="100", F3="10", D5="23", F5=expected)
assert cells("formulas")["F5"]["value"] == "46"
assert inputs("undo") == original
for cell in ("D3", "F3", "D5", "F5"):
    assert cells("formulas")[cell]["style"]["bold"] == (sys.argv[2] == "visible-full"), cell
for cell in ("D4", "E5"):
    assert not cells("formulas")[cell]["style"]["bold"], cell
PY
    exit 0
fi
if [[ ${2:-} == corners || ${2:-} == visible ]]; then
    if [[ $2 == visible ]]; then
        xdotool key --delay 180 ctrl+Home Down Down shift+Right shift+Down
        if [[ ${WXELE_VISIBLE_MENU:-0} == 1 ]]; then
            xdotool sleep .5 key --delay 250 shift+F10 End Up Up Return
        else
            xdotool sleep .5 key alt+semicolon
        fi
        sleep .6
        # Incompatible dimensions must never spill into the hidden gaps.
        printf '1\t2\t3' | xclip -selection clipboard -in
        xdotool sleep .4 key ctrl+v sleep .8 key ctrl+s sleep .9
        "$1" --inspect "$book" > "$scratch/blocked"
        printf '2024/2/29\t大阪\n京都\t=A3+1' | xclip -selection clipboard -in
        xdotool sleep .4 key ctrl+v sleep .8 key ctrl+s sleep .9
        "$1" --inspect "$book" > "$scratch/normal"
        xdotool key ctrl+z sleep .7 key ctrl+s sleep 1
        "$1" --inspect "$book" > "$scratch/normal-undo"
        printf '東京\t大阪\n京都\t神戸' | xclip -selection clipboard -in
        xdotool sleep .4 key ctrl+shift+v sleep .8 key ctrl+s sleep .9
        "$1" --inspect "$book" > "$scratch/values"
        xdotool key ctrl+z sleep .7 key ctrl+s sleep 1
        "$1" --inspect "$book" > "$scratch/undo"
        python3 - "$scratch" <<'PY'
import json, sys
def inputs(stage):
    cells = json.load(open(sys.argv[1] + "/" + stage))["content"]["Sheets"][0]["cells"]
    return {k:c["input"] for k,c in cells.items() if c["input"]}
original = dict(A3="100", B3="8", C3="10", A4="777", C4="888", A5="23", B5="999", C5="=A5*2")
from datetime import date
serial = (date(2024,2,29) - date(1899,12,30)).days
print("Normal paste", inputs("normal"))
assert inputs("normal") == dict(original, A3=str(serial), C3="大阪", A5="京都", C5="=A3+1")
cells = json.load(open(sys.argv[1] + "/normal"))["content"]["Sheets"][0]["cells"]
assert cells["A3"]["display"] == "2024/02/29", cells["A3"]
assert cells["C5"]["value"] == str(serial + 1)
assert inputs("normal-undo") == original
print("Visible values", inputs("values"))
assert inputs("blocked") == original == inputs("undo")
assert inputs("values") == dict(original, A3="東京", C3="大阪", A5="京都", C5="神戸")
PY
    else
        xdotool mousemove --window "$window" 205 248 sleep .3 click 1 sleep .4 keydown ctrl
        for pos in "80 208" "205 208" "80 248"; do
            xdotool mousemove --window "$window" $pos sleep .3 click 1 sleep .4
        done
        xdotool keyup ctrl sleep .3
    fi
    xdotool key ctrl+c sleep .6
    copied=$(timeout 3 xclip -selection clipboard -o)
    [[ $copied == $'100\t10\n23\t46' ]] || { echo "Unexpected clipboard: $copied"; exit 1; }
    if [[ $2 == visible ]]; then
        xdotool key --delay 150 ctrl+Home Right Right Down Down Down Down
    else
        xdotool key --delay 150 ctrl+Home Right Right Right Down Down
    fi
    xdotool key ctrl+v sleep .8 key ctrl+s sleep 1
    "$1" --inspect "$book" > "$scratch/result"
    xdotool key ctrl+z sleep .6 key ctrl+s sleep 1
    "$1" --inspect "$book" > "$scratch/restored"
    python3 - "$scratch" "$2" <<'PY'
import json, sys
def inputs(stage):
    cells = json.load(open(sys.argv[1] + "/" + stage))["content"]["Sheets"][0]["cells"]
    return {k:c["input"] for k,c in cells.items() if c["input"]}
saved, original = inputs("result"), inputs("restored")
print(saved)
assert original == dict(A3="100", B3="8", C3="10", A4="777", C4="888", A5="23", B5="999", C5="=A5*2")
if sys.argv[2] == "visible":
    assert saved == dict(original, D6="100", E6="10", D7="23", E7="=C7*2")
else:
    assert saved == dict(original, D3="100", E3="10", D4="23", E4="=C4*2")
PY
    exit 0
fi
if [[ ${2:-} == borders ]]; then
    for stage in outline cleared; do
        xdotool mousemove --window "$window" 80 208 sleep .3 click 1 sleep .5
        xdotool keydown ctrl sleep .3 mousemove --window "$window" 205 208 sleep .3 click 1 sleep .4 keyup ctrl
        if [[ $stage == outline ]]; then
            xdotool key ctrl+shift+7
        else
            xdotool key ctrl+shift+minus
        fi
        xdotool sleep .6 key ctrl+s sleep 1 mousemove --window "$window" 390 310 click 1 sleep .5
        "$1" --export-print "$book" "$scratch/$stage.pdf"
        cp "$book" "$scratch/$stage.xlsx"
        python3 - "$window" "$scratch/$stage.screen" <<'PY'
import ctypes as c, sys
x = c.CDLL("libX11.so.6")
x.XOpenDisplay.restype = x.XGetImage.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
image = c.c_void_p(x.XGetImage(display, int(sys.argv[1]), 0, 0, 960, 600, -1, 2))
with open(sys.argv[2], "w") as out:
    for col in (80, 143, 205):
        print(min(x.XGetPixel(image, col, y) & 255 for y in range(195, 201)), file=out)
PY
    done
    python3 -B - "$scratch" <<'PY'
import runpy, sys, zipfile, xml.etree.ElementTree as ET
from pathlib import Path
root = Path(sys.argv[1])
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
for stage in ("outline", "cleared"):
    with zipfile.ZipFile(root / (stage + ".xlsx")) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        styles = ET.fromstring(book.read("xl/styles.xml"))
        for key in ("A3", "B3", "C3"):
            cell = sheet.find(f".//{{*}}c[@r='{key}']")
            style = styles.find("{*}cellXfs")[int(cell.get("s", 0))]
            border = styles.find("{*}borders")[int(style.get("borderId", 0))]
            for side in ("left", "right", "top", "bottom"):
                line = border.find("{*}" + side)
                assert bool(line is not None and line.get("style")) == (stage == "outline" and key != "B3"), (stage, key, side)
    ops = list(commands(root / (stage + ".pdf")))
    lines = [op for op in ops if isinstance(op, bytes) and op.endswith((b" m", b" l"))]
    pixels = list(map(int, (root / (stage + ".screen")).read_text().split()))
    if stage == "outline":
        assert len(lines) == 16 and ops.count(b"S") == 8, lines
        # Each box spans 48 pt. B3 must not have a horizontal stroke.
        segments = set()
        for start, end in zip(lines[::2], lines[1::2]):
            x, y, x2, y2 = (round(float(n)) for n in start.split()[:2] + end.split()[:2])
            segments.add((x, y, x2, y2))
        for left in (50, 146):
            for y in (693, 708):
                assert (left, y, left + 48, y) in segments, segments
        assert max(pixels[0], pixels[2]) + 40 < pixels[1], pixels
    else:
        assert not lines and b"S" not in ops, lines
        assert min(pixels) > 220, pixels
    print(stage, "verified XLSX edges, PDF strokes and screen pixels", pixels)
PY
    exit 0
fi
# Remove B3 from A3:C3 and verify the remaining cells through the clipboard.
xdotool mousemove --window "$window" 80 208 sleep .3 mousedown 1 sleep .3
xdotool mousemove --window "$window" 205 208 sleep .4 mouseup 1 sleep .5
xdotool keydown ctrl sleep .3 mousemove --window "$window" 143 208 sleep .3 click 1 sleep .4 keyup ctrl
xdotool key ctrl+c sleep .6
copied=$(timeout 3 xclip -selection clipboard -o)
[[ $copied == $'100\t10' ]] || { echo "After deselection: $copied"; exit 1; }
echo "Ctrl+click removed only B3"
xdotool key Escape sleep .5
# Format A3 and C3 together without changing the intervening cell.
xdotool mousemove --window "$window" 80 208 sleep .3 click 1 sleep .5
xdotool keydown ctrl sleep .3
if [[ ${2:-} == drag ]]; then
    xdotool mousemove --window "$window" 205 187 sleep .3 mousedown 1 sleep .3
    xdotool mousemove --window "$window" 205 208 sleep .3 mouseup 1
else
    xdotool mousemove --window "$window" 205 208 sleep .3 click 1
fi
xdotool sleep .4 keyup ctrl
sleep .5
xdotool key ctrl+b sleep .6 key Escape sleep .3 key ctrl+i sleep .6
# Copy in reverse selection order. B3 (8) must not appear in either paste.
xdotool mousemove --window "$window" 205 208 sleep .3 click 1 sleep .4
xdotool keydown ctrl sleep .3 mousemove --window "$window" 80 208 sleep .3 click 1 sleep .4 keyup ctrl
xdotool key ctrl+c sleep .6
copied=$(timeout 3 xclip -selection clipboard -o)
[[ $copied == $'100\t10' ]] || { echo "Unexpected clipboard: $copied"; exit 1; }
xdotool key --delay 150 ctrl+Home Right Right Right Down Down
xdotool key ctrl+v sleep .8 key ctrl+s
sleep 1
"$1" --inspect "$book" > "$scratch/result"
if [[ -n $replay ]]; then cp -- "$book" "$replay/result.xlsx"; fi
python3 - "$scratch/result" "${2:-click}" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
styles = {key: (v["style"]["bold"], v["style"]["italic"]) for key,v in cells.items()}
print(styles)
assert styles["A3"] == (True, False)
assert styles["B3"] == (False, False)
assert styles["C3"] == (True, True)
assert cells["D3"]["value"] == "100" and styles["D3"] == styles["A3"]
assert cells["E3"]["value"] == "10" and styles["E3"] == styles["C3"]
assert styles.get("C2", (False, False)) == (sys.argv[2] == "drag",) * 2
PY
# A single Delete must skip B3 and retain the formatting on both cleared cells.
xdotool key Escape sleep .3 mousemove --window "$window" 80 208 sleep .3 click 1 sleep .5
xdotool keydown ctrl sleep .3 mousemove --window "$window" 205 208 sleep .3 click 1 sleep .4 keyup ctrl
xdotool key Delete sleep .6 key ctrl+s sleep 1
"$1" --inspect "$book" >"$scratch/cleared"
if [[ -n $replay ]]; then cp -- "$book" "$replay/cleared.xlsx"; fi
xdotool key ctrl+z sleep .6 key ctrl+s sleep 1
"$1" --inspect "$book" >"$scratch/undone"
python3 - "$scratch/result" "$scratch/cleared" "$scratch/undone" <<'PY'
import json, sys
before, cleared, undone = [json.load(open(p))["content"]["Sheets"][0]["cells"] for p in sys.argv[1:]]
for key in ("A3", "B3", "C3", "D3", "E3"):
    assert cleared[key]["input"] == ("" if key in ("A3","C3") else before[key]["input"]), key
    assert cleared[key]["style"] == before[key]["style"], key
    assert undone[key]["input"] == before[key]["input"], key
    assert undone[key]["style"] == before[key]["style"], key
print("Delete cleared only A3 and C3, kept styles and one undo restored both")
PY
xdotool mousemove --window "$window" 80 208 sleep .3 click 1 sleep .5
xdotool keydown ctrl sleep .3 mousemove --window "$window" 205 208 sleep .3 click 1 sleep .4 keyup ctrl
sleep .4
xdotool type --delay 130 '=E3+1'
xdotool sleep .5 key ctrl+Return sleep .7 key ctrl+s sleep 1
"$1" --inspect "$book" >"$scratch/filled"
if [[ -n $replay ]]; then cp -- "$book" "$replay/filled.xlsx"; fi
python3 - "$scratch/filled" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
for key, formula, value in [("A3", "=C3+1", "12"), ("B3", "8", "8"), ("C3", "=E3+1", "11")]:
    cell = cells[key]
    assert (cell["input"], cell["value"]) == (formula, value), (key, cell["input"], cell["value"])
print("Ctrl+Enter rebased both formulas and skipped B3")
PY
# Drag the border of the first selected heading, not the active one.
for axis in widths heights; do
    if [[ $axis == widths ]]; then
        first="80 143"; third="205 143"; border="108 143"; target="144 143"
    else
        first="20 168"; third="20 208"; border="20 177"; target="20 207"
    fi
    xdotool mousemove --window "$window" $first sleep .3 click 1 sleep .4
    xdotool keydown ctrl sleep .2 mousemove --window "$window" $third sleep .3 click 1 sleep .4 keyup ctrl
    xdotool mousemove --window "$window" $border sleep .3 mousedown 1 sleep .3
    xdotool mousemove --window "$window" $target sleep .4 mouseup 1 sleep .5 key ctrl+s sleep 1
    "$1" --inspect "$book" >"$scratch/$axis"
    if [[ -n $replay ]]; then cp -- "$book" "$replay/$axis.xlsx"; fi
    xdotool key ctrl+z sleep .6 key ctrl+s sleep 1
    "$1" --inspect "$book" >"$scratch/restored"
    python3 - "$scratch" "$axis" <<'PY'
import json, sys
root, axis = sys.argv[1:]
def sizes(name):
    return json.load(open(root + "/" + name))["content"]["Sheets"][0][axis]
before, after = sizes("filled"), sizes(axis)
assert after.get("1") == after.get("3") and after.get("1") != before.get("1"), (axis, before, after)
assert after.get("2") == before.get("2"), (axis, before, after)
assert sizes("restored") == before, (axis, sizes("restored"), before)
print("Disjoint resize and undo passed", axis, after)
PY
done
# Copy the relative formula at C3 to A4 and C4, then repeat as values.
for mode in ctrl+v ctrl+shift+v; do
    xdotool key Escape sleep .4 mousemove --window "$window" 205 208 sleep .3 click 1 sleep .5 key ctrl+c sleep .6
    xdotool mousemove --window "$window" 80 228 sleep .3 click 1 sleep .4
    xdotool keydown ctrl sleep .3 mousemove --window "$window" 205 228 sleep .3 click 1 sleep .4 keyup ctrl
    xdotool sleep .4 key "$mode" sleep .7 key ctrl+s sleep 1
    "$1" --inspect "$book" >"$scratch/pasted"
    if [[ -n $replay ]]; then
        stage=formulas
        if [[ $mode == ctrl+shift+v ]]; then stage=values; fi
        cp -- "$book" "$replay/$stage.xlsx"
    fi
    xdotool key ctrl+z sleep .7 key ctrl+s sleep 1
    "$1" --inspect "$book" >"$scratch/restored"
    python3 - "$scratch" "$mode" <<'PY'
import json, sys
root, mode = sys.argv[1:]
def cells(name):
    return json.load(open(root + "/" + name))["content"]["Sheets"][0]["cells"]
after, restored = cells("pasted"), cells("restored")
formula = mode == "ctrl+v"
for key, expr, result in [("A4", "=C4+1", "2"), ("C4", "=E4+1", "1")]:
    cell = after.get(key, {})
    expected = (expr, result) if formula else ("11", "11")
    assert (cell.get("input"), cell.get("value")) == expected, (key, mode, cell.get("input"), cell.get("value"))
    assert not restored.get(key, {}).get("input"), key
assert not after.get("B4", {}).get("input")
print("Disjoint paste and undo passed", mode)
PY
done
# Delete A and C, undo once, and insert before the restored selection.
xdotool key Escape sleep .4 mousemove --window "$window" 80 143 sleep .3 click 1 sleep .4
xdotool keydown ctrl sleep .3 mousemove --window "$window" 205 143 sleep .3 click 1 sleep .4 keyup ctrl
for stage in deleted original inserted reverted; do
    case $stage in
        deleted) xdotool key ctrl+minus ;;
        inserted) xdotool key ctrl+shift+equal ;;
        *) xdotool key ctrl+z ;;
    esac
    xdotool sleep .7 key ctrl+s sleep 1
    "$1" --inspect "$book" >"$scratch/$stage"
    if [[ -n $replay && ( $stage == deleted || $stage == inserted ) ]]; then
        cp -- "$book" "$replay/$stage.xlsx"
    fi
done
python3 - "$scratch" <<'PY'
import json, sys
def inputs(stage):
    cells = json.load(open(sys.argv[1] + "/" + stage))["content"]["Sheets"][0]["cells"]
    return {key: cell["input"] for key, cell in cells.items() if cell["input"]}
assert inputs("deleted") == {"A3":"8", "B3":"100", "C3":"10"}, inputs("deleted")
assert inputs("original") == inputs("reverted") == inputs("filled")
assert inputs("inserted") == {"B3":"=E3+1", "C3":"8", "E3":"=G3+1", "F3":"100", "G3":"10"}, inputs("inserted")
print("Disjoint delete, undo, insert and formula updates passed")
PY
# Independently fit A and C, then hide and restore both in one operation.
xdotool key Escape sleep .4 mousemove --window "$window" 80 143 sleep .3 click 1 sleep .4
xdotool keydown ctrl sleep .3 mousemove --window "$window" 205 143 sleep .3 click 1 sleep .4 keyup ctrl
xdotool mousemove --window "$window" 108 143 sleep .4 click --repeat 2 --delay 110 1
xdotool sleep .7 key ctrl+s sleep 1
"$1" --inspect "$book" >"$scratch/fitted"
if [[ -n $replay ]]; then cp -- "$book" "$replay/fitted.xlsx"; fi
xdotool key ctrl+0 sleep .7 key ctrl+s sleep 1
"$1" --inspect "$book" >"$scratch/hidden"
if [[ -n $replay ]]; then cp -- "$book" "$replay/hidden.xlsx"; fi
xdotool key ctrl+z sleep .7 key ctrl+s sleep 1
"$1" --inspect "$book" >"$scratch/shown"
python3 - "$scratch" <<'PY'
import json, sys
def sheet(name):
    return json.load(open(sys.argv[1] + "/" + name))["content"]["Sheets"][0]
fit, hidden, shown = [sheet(stage) for stage in ("fitted", "hidden", "shown")]
widths = fit["widths"]
assert set(widths) == {"1", "3"}, widths
assert hidden["hidden_columns"] == [1, 3], hidden["hidden_columns"]
assert not shown["hidden_columns"] and shown["widths"] == widths
print("Disjoint autofit, hide and undo passed", widths)
PY
ISOLATED
