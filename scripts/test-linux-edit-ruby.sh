#!/usr/bin/env bash
# A single F2 edit changes both sides of a styled, annotated name.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/name.xlsx"
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
python3 -B - "$book" <<'PY'
import sys, zipfile
sheet = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<cols><col min="1" max="1" width="36" customWidth="1"/></cols>
<sheetData><row r="1" ht="40" customHeight="1"><c r="A1" t="inlineStr" ph="1"><is>
<r><t>旧</t></r><r><rPr><b/></rPr><t>𠮷野</t></r><r><t>様</t></r>
<rPh sb="1" eb="4"><t>よしの</t></rPh>
<phoneticPr fontId="0" type="Hiragana" alignment="center"/>
</is></c></row></sheetData></worksheet>"""
with zipfile.ZipFile("examples/売上集計.xlsx") as source, zipfile.ZipFile(sys.argv[1], "x") as out:
    for part in source.namelist():
        out.writestr(part, sheet.encode() if part == "xl/worksheets/wxele-sheet1.xml" else source.read(part))
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 720
sleep 1
xdotool key --delay 175 ctrl+Home F2 Home Delete a b End BackSpace z Return
sleep .6
xdotool key --delay 300 ctrl+z ctrl+y
sleep .6
save_changed_workbook "$book"
"$1" --portable-fonts --export-print "$book" "$scratch/name.pdf" --locale ja-JP
python3 -B - "$book" "$scratch/name.pdf" <<'PY'
import pathlib, runpy, sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    cell = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml")).find(".//{*}c[@r='A1']")
    if cell.get("t") == "s":
        cell = ET.fromstring(book.read("xl/sharedStrings.xml"))[int(cell.findtext("{*}v"))]
    runs = cell.findall(".//{*}r")
    text = "".join(r.findtext("{*}t") for r in runs)
    assert text == "ab𠮷野z", ET.tostring(cell, encoding="unicode")
    ruby = [(r.get("sb"), r.get("eb"), r.findtext("{*}t")) for r in cell.findall(".//{*}rPh")]
    assert ruby == [("2", "5", "よしの")], ruby
    assert any(r.findtext("{*}t") == "𠮷野" and r.find("{*}rPr/{*}b") is not None for r in runs)
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
printed = "".join(op for op in commands(pathlib.Path(sys.argv[2])) if isinstance(op, str))
assert "よしの" in printed and "𠮷野" in printed, printed
print("Verified edited name, bold run, UTF-16 reading range and printed reading")
PY
ISOLATED
