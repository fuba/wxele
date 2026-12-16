#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config" XDG_STATE_HOME="$scratch/state" ICED_BACKEND=tiny-skia
pids=()
cleanup() {
    for pid in "${pids[@]}"; do
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    rm -rf -- "$scratch"
}
trap cleanup EXIT
launch() {
    XDG_STATE_HOME="$scratch/$2" "$binary" --open "$1" --ribbon "$2" &
    app=$!
    pids+=("$app")
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
export MODE=${2:-plain}
export RANGE_RUBY=no
if [[ $MODE == range-ruby ]]; then RANGE_RUBY=yes; MODE=pages; fi
export PASTE_PARAGRAPHS=no
if [[ $MODE == paste-paragraphs ]]; then PASTE_PARAGRAPHS=yes; MODE=paragraphs; fi
export PARAGRAPHS=no
if [[ $MODE == paragraphs ]]; then PARAGRAPHS=yes; MODE=pages; fi
export APPEND_ROW=no
export EDIT_PARTS=no
if [[ $MODE == parts ]]; then EDIT_PARTS=yes; MODE=multiline; fi
export MULTILINE=no
if [[ $MODE == multiline ]]; then MULTILINE=yes; MODE=grow; fi
if [[ $MODE == expanded ]]; then MODE=pages; fi
export WIDEN_TABLE=no
if [[ $MODE == widen ]]; then MODE=pages; WIDEN_TABLE=yes; fi
export GROW_TABLE=no
if [[ $MODE == grow ]]; then GROW_TABLE=yes; MODE=append; fi
if [[ $MODE == append ]]; then
    MODE=pages
    APPEND_ROW=yes
fi
if [[ $MODE == rich || $MODE == pages ]]; then
# Supply known UTF-16 reading offsets and a merged heading in the source XLSX.
python3 - "$scratch/table.xlsx" <<'PY'
import os, sys, zipfile
sheet = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<cols><col min="1" max="1" width="20" customWidth="1"/>
<col min="2" max="3" width="10" customWidth="1"/></cols>
<sheetData><row r="1">
<c r="A1" t="inlineStr"><is><t>品名</t></is></c>
<c r="C1" s="1" t="inlineStr"><is><t>合計</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr" ph="1"><is>
<r><t>😀鉛</t></r><r><rPr><i/><color rgb="FFCC3322"/></rPr><t>筆</t></r>
<rPh sb="2" eb="4"><t>えんぴつ</t></rPh>
<phoneticPr fontId="0" alignment="center" type="noConversion"/></is></c>
<c r="B2"><v>3</v></c><c r="C2"><f>B2*120</f><v>360</v></c></row></sheetData>
<mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells></worksheet>"""
pages = os.environ["MODE"] == "pages"
if pages:
    detail = "".join(
        f'<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>明細{r:03}</t></is></c>'
        f'<c r="B{r}"><v>1</v></c><c r="C{r}"><v>{r}</v></c></row>'
        for r in range(3, 103)
    )
    sheet = sheet.replace("</sheetData>", detail + "</sheetData>")
    sheet = sheet.replace('<row r="3">', '<row r="3" ht="72" customHeight="1">')
    for index, col in enumerate("ABC", 3):
        sheet = sheet.replace(f'<c r="{col}3"', f'<c r="{col}3" s="{index}"')
with zipfile.ZipFile("examples/売上集計.xlsx") as source, zipfile.ZipFile(sys.argv[1], "w") as dest:
    for name in source.namelist():
        data = source.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            data = sheet.encode()
        if pages and name == "xl/workbook.xml":
            titles = """<definedNames><definedName name="_xlnm.Print_Titles" localSheetId="0">'売上集計'!$1:$1</definedName></definedNames>"""
            data = data.replace(b"</sheets>", b"</sheets>" + titles.encode())
        if pages and name == "xl/styles.xml":
            formats = "".join(
                f'<xf xfId="0" fontId="0" applyAlignment="1"><alignment vertical="{align}"/></xf>'
                for align in ("top", "center", "bottom")
            )
            data = data.replace(b'<cellXfs count="3">', b'<cellXfs count="6">')
            data = data.replace(b"</cellXfs>", formats.encode() + b"</cellXfs>")
        if name == "xl/styles.xml":
            data = data.replace(b"<bottom/>", b'<bottom style="double"><color rgb="FF346699"/></bottom>')
        dest.writestr(name, data)
PY
launch "$scratch/table.xlsx" ホーム
sheet_window=$window
xdotool key --delay 160 ctrl+Home ctrl+b ctrl+shift+End ctrl+c
else
printf '品名,個数,合計\n鉛筆,3,\n' >"$scratch/table.csv"
launch "$scratch/table.csv" ホーム
xdotool key --delay 160 ctrl+Home Down Right Right
xdotool type --delay 160 '=B2*120'
xdotool key --delay 160 Return ctrl+Home shift+Right shift+Right shift+Down ctrl+c
fi
sleep 0.6
timeout 3 xclip -selection clipboard -o | grep -F '360'
book="$scratch/report.docx"
cp examples/案内状.docx "$book"
launch "$book" 挿入
xdotool mousemove --window "$window" 375 82 sleep 0.3 click 1 sleep 0.8
xdotool key --delay 250 ctrl+z ctrl+y
sleep 0.6
save_changed_workbook "$book"
"$binary" --export-print "$book" "$scratch/report.pdf"
python3 - "$book" "$scratch/report.pdf" <<'PY'
from pathlib import Path
import os, runpy, sys, zipfile
import xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as doc:
    root = ET.fromstring(doc.read("word/document.xml"))
table = root.find("{*}body/{*}tbl")
assert table is not None
rows = [["".join(t.text or "" for t in cell.iterfind(".//{*}t")) for cell in row.findall("{*}tc")]
        for row in table.findall("{*}tr")]
pages = os.environ["MODE"] == "pages"
rich = os.environ["MODE"] in ("rich", "pages")
headers = [r.find("{*}trPr/{*}tblHeader") is not None for r in table.findall("{*}tr")]
assert headers == [pages] + [False] * (len(rows) - 1), headers
if rich:
    assert table.find("{*}tr/{*}tc/{*}p/{*}r/{*}rPr/{*}b") is not None, "Lost bold heading"
    assert table.find("{*}tr/{*}tc/{*}tcPr/{*}gridSpan") is not None
    ruby = table.find(".//{*}ruby")
    assert ruby is not None, rows
    val = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}val"
    width = val.replace("}val", "}w")
    grid = [int(col.get(width)) for col in table.findall("{*}tblGrid/{*}gridCol")]
    assert len(grid) == 3 and abs(grid[1]-grid[2]) <= 1 and 1.9 < grid[0]/grid[1] < 2.1, grid
    assert sum(grid) == int(table.find("{*}tblPr/{*}tblW").get(width))
    merged = table.find("{*}tr/{*}tc/{*}tcPr/{*}tcW")
    assert int(merged.get(width)) == grid[0] + grid[1], grid
    print("DOCX grid in twips:", grid)
    runs = ruby.findall("{*}rubyBase/{*}r")
    assert [r.find("{*}t").text for r in runs] == ["鉛", "筆"], ET.tostring(ruby, encoding="unicode")
    assert runs[1].find("{*}rPr/{*}i") is not None
    assert runs[1].find("{*}rPr/{*}color").get(val) == "CC3322"
    edge = table.find(".//{*}tcBorders/{*}bottom")
    assert edge is not None and edge.get(val) == "double"
    assert edge.get(val.replace("}val", "}color")) == "346699"
    assert ruby.find("{*}rt/{*}r/{*}t").text == "えんぴつ"
    assert rows[:2] == [["品名","合計"], ["😀えんぴつ鉛筆","3","360"]], rows
else:
    assert rows == [["品名","個数","合計"], ["鉛筆","3","360"]], rows
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
items = list(commands(Path(sys.argv[2])))
if pages:
    assert len(rows) == 102
    tall = table.findall("{*}tr")[2]
    height = tall.find("{*}trPr/{*}trHeight")
    assert height is not None and height.get(val) == "1440"
    assert height.get(val.replace("}val", "}hRule")) == "atLeast"
    assert [tc.find("{*}tcPr/{*}vAlign").get(val) for tc in tall.findall("{*}tc")] == ["top", "center", "bottom"]
    # The first detail is top-aligned. Its quantity is centered, and the
    # amount is bottom-aligned. Compare PDF baselines, not just XML flags.
    start = items.index("明")
    glyphs = [(v, items[i-1]) for i, v in enumerate(items) if i >= start and isinstance(v, str)]
    assert "".join(v for v, _ in glyphs[:8]) == "明細00313明"
    top, middle, bottom, following = [float(glyphs[i][1].split()[-2]) for i in (0, 5, 6, 7)]
    assert abs(top - following - 72) < .1, (top, following)
    assert top - middle > 15 and middle - bottom > 15
    assert abs((top + bottom) / 2 - middle) < 3, (top, middle, bottom)
    print("Printed row height and baselines (pt):", top-following, top, middle, bottom)
    printed = []
    for op in items:
        if isinstance(op, tuple) and op[0] == "page":
            printed.append("")
        elif isinstance(op, str):
            printed[-1] += op
    relevant = [page for page in printed if "明細" in page]
    assert len(relevant) >= 2
    assert all(page.count("品名") == page.count("合計") == 1
               and page.index("品名") < page.index("明細") for page in relevant), relevant
    import re
    details = re.findall(r"明細[0-9]+", "".join(printed))
    assert details == [f"明細{r:03}1{r}" for r in range(3, 103)], details
    print("Repeated merged header and 100 ordered detail lines verified across", len(relevant), "pages.")
if rich:
    glyph = items.index("筆")
    assert items[glyph-4] == b"0.8 0.2 0.13333334 rg", items[glyph-4:glyph]
    strokes = [i for i, v in enumerate(items) if v == b"0.20392157 0.4 0.6 RG"]
    assert len(strokes) >= 2
    first, second = strokes[:2]
    # The blue double border spans the third column, after the merged header.
    x1, x2 = [float(items[first+i].split()[0]) for i in (2, 3)]
    assert abs(abs(x2 - x1) - grid[2] / 20.) < .1, (x1, x2, grid)
    assert items[first+1] == items[second+1] == b"0.625 w"
    y1, y2 = [float(items[i+2].split()[1]) for i in (first, second)]
    assert abs(abs(y1 - y2) + .625 - 2.) < .15, (y1, y2)
text = "".join(v for v in items if isinstance(v, str))
for label in ["2027年1月18日", "品名", "鉛筆", "えんぴつ" if rich else "個数", "360", "お取引先各位"]:
    assert label in text, (label, text)
print("Spreadsheet selection, formula result, DOCX table and printed text verified.")
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
if [[ $MODE == pages ]]; then
    # Release the source file before reopening it for Save As.
    kill "$app"
    wait "$app" || true
    unset 'pids[-1]'
    export PATH="$scratch:$PATH" TABLE_DOC="$scratch/legacy.doc"
    cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$TABLE_DOC"
PICKER
    chmod +x "$scratch/zenity"
    if [[ $PARAGRAPHS == yes ]]; then
        python3 - "$book" <<'PY'
from pathlib import Path
import sys, zipfile
book = Path(sys.argv[1])
tmp = book.with_suffix(".tmp")
with zipfile.ZipFile(book) as src, zipfile.ZipFile(tmp, "w") as out:
    for name in src.namelist():
        data = src.read(name)
        if name == "word/document.xml":
            first = "明細005</w:t></w:r></w:p>".encode()
            assert data.count(first) == 1
            second = ('<w:p><w:pPr><w:jc w:val="right"/></w:pPr>'
                      '<w:r><w:rPr><w:b/></w:rPr><w:t>港区</w:t></w:r></w:p>')
            data = data.replace(first, first + second.encode())
        out.writestr(name, data)
tmp.replace(book)
PY
    fi
    cp "$book" "$scratch/edited.docx"
    launch "$book" ホーム
    xdotool key ctrl+shift+s
    timeout 15 bash -c 'until test -s "$TABLE_DOC"; do sleep .1; done'
    sleep .6
    kill "$app"
    wait "$app" || true
    unset 'pids[-1]'
    check_jump() {
        xdotool mousemove --window "$window" "$1" 206 sleep .3 click 1 sleep .5
        xdotool key --delay 100 ctrl+a ctrl+c
        sleep .3
        timeout 3 xclip -selection clipboard -o | grep -Fx "$2"
    }
    for book in "$scratch/edited.docx" "$TABLE_DOC"; do
        launch "$book" ホーム
        check_jump 244 明細005
        if [[ $RANGE_RUBY == yes ]]; then
            xdotool windowfocus --sync "$sheet_window"
            xdotool key --delay 170 ctrl+Home Down ctrl+c
            sleep .5
            timeout 3 xclip -selection clipboard -o | grep -Fx 😀鉛筆
            xdotool windowfocus --sync "$window"
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .9
            save_changed_workbook "$book"
            "$binary" --export-print "$book" "$book.pdf"
            continue
        fi
        if [[ ${2:-} == expanded ]]; then
            xdotool mousemove --window "$window" 501 206 sleep .3 click 1 sleep .8
            read_cell() {
                printf pending | xclip -selection clipboard
                xdotool key --delay 130 ctrl+a ctrl+c
                sleep .3
                timeout 3 xclip -selection clipboard -o
            }
            # The reading above the second cell must not enter its input or clipboard.
            xdotool mousemove --window "$window" 130 262 click 1 sleep .5
            base=$(read_cell)
            echo "Ruby base in editor: $base"
            [[ $base == 😀鉛筆 ]]
            xdotool mousemove --window "$window" 130 640 click 1 sleep .5
            selected=$(read_cell)
            echo "Expanded selection: $selected"
            [[ $selected == 明細015 ]]
            xdotool mousemove --window "$window" 130 650 click 5 sleep .6
            next=$(read_cell)
            echo "After wheel: $next"
            [[ $next =~ ^明細0[23][0-9]$ ]]
            xdotool click 4 sleep .6
            xdotool mousemove --window "$window" 130 640 click 1 sleep .5
            [[ $(read_cell) == "$selected" ]]
            printf '東京支店' | xclip -selection clipboard
            xdotool key ctrl+v sleep .5 key Return sleep .6
            check_jump 82 品名
            save_changed_workbook "$book"
            "$binary" --inspect "$book" | python3 -c '
import json, sys
rows = [p["text"] for p in json.load(sys.stdin)["content"]["Text"]]
i = rows.index("東京支店")
assert rows[i-3:i+4] == ["明細014","1","14","東京支店","1","15","明細016"]
assert "明細102" in rows and "明細015" not in rows'
            "$binary" --export-print "$book" "$book.pdf"
            continue
        fi
        if [[ ${2:-} == widen ]]; then
            printf '東京支店\t3\t015\t受注\t担当甲\n大阪支店\t4\t024\t発送\t担当乙' | xclip -selection clipboard -silent 2>/dev/null
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .9
            xdotool key --delay 120 ctrl+a ctrl+c
            sleep .3
            timeout 3 xclip -selection clipboard -o | grep -Fx 東京支店
            save_changed_workbook "$book"
            "$binary" --inspect "$book" | python3 -c '
import json, sys
rows = [p["text"] for p in json.load(sys.stdin)["content"]["Text"]]
i = rows.index("東京支店")
assert rows[i-5] == "明細004" and rows[i+10] == "明細007", rows[i-5:i+11]
assert rows[i:i+10] == ["東京支店","3","015","受注","担当甲","大阪支店","4","024","発送","担当乙"]
assert "明細102" in rows and "😀鉛筆" in rows'
            "$binary" --export-print "$book" "$book.pdf"
            continue
        fi
        if [[ $PARAGRAPHS == yes ]]; then
            check_jump 495 港区
            printf '港区芝' | xclip -selection clipboard -silent 2>/dev/null
            xdotool key ctrl+v sleep .6
            check_jump 396 明細005
            if [[ $PASTE_PARAGRAPHS == yes ]]; then
                check_jump 495 港区芝
                printf '"東京支店\r\n芝公園\r\n本館"\t3\t015\r\n大阪支店\t4\t024' | xclip -selection clipboard -silent 2>/dev/null
                xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .9
                check_jump 396 東京支店
            fi
        fi
        if [[ $APPEND_ROW == yes ]]; then
            printf '東京支店\t3\t015\n大阪支店\t4\t024' | xclip -selection clipboard -silent 2>/dev/null
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .7
            xdotool key --delay 120 ctrl+a ctrl+c
            sleep .3
            timeout 3 xclip -selection clipboard -o | grep -Fx 東京支店
        fi
        check_jump 125 明細003
        check_jump 82 品名
        if [[ $APPEND_ROW == yes ]]; then
            # The first header spans two physical columns. Do not shift the
            # last column into the hidden position or shorten the header.
            printf '品目\t\t総額' | xclip -selection clipboard -silent 2>/dev/null
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .7
            xdotool key --delay 120 ctrl+a ctrl+c
            sleep .3
            timeout 3 xclip -selection clipboard -o | grep -Fx 品目
            printf '不正\t隠れた値\t不正' | xclip -selection clipboard -silent 2>/dev/null
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .7
            # Copy the entire table, including rows outside the visible window.
            xdotool mousemove --window "$window" 429 206 sleep .3 click 1 sleep .7
            timeout 3 xclip -selection clipboard -o > "$scratch/table.tsv"
            timeout 3 xclip -selection clipboard -t text/html -o > "$scratch/table.html"
            python3 - "$scratch" <<'CHECK_COPY'
import csv, pathlib, sys
root = pathlib.Path(sys.argv[1])
with (root / "table.tsv").open(encoding="utf8", newline="") as f:
    rows = list(csv.reader(f, delimiter="\t"))
assert rows[0] == ["品目", "", "総額"], rows[0]
assert ["東京支店", "3", "015"] in rows
assert ["大阪支店", "4", "024"] in rows
assert rows[-1][0] == "明細102", rows[-1]
assert b'colspan="2"' in (root / "table.html").read_bytes()
CHECK_COPY
            if [[ $2 == grow ]]; then
                # Paste into another document before testing the spreadsheet destination.
                (
                    target="$scratch/returned-${book##*.}.docx"
                    cp examples/案内状.docx "$target"
                    launch "$target" 挿入
                    trap 'kill "$app" 2>/dev/null || true; wait "$app" || true' EXIT
                    xdotool mousemove --window "$window" 375 82 sleep .3 click 1 sleep .8
                    save_changed_workbook "$target"
                    "$binary" --export-print "$target" "$target.pdf"
                    python3 - "$target" <<'CHECK_WORD'
import runpy, sys, zipfile
from pathlib import Path
from xml.etree import ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as doc:
    table = ET.fromstring(doc.read("word/document.xml")).find(".//{*}tbl")
ns = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
widths = [int(col.get(ns+"w")) for col in table.findall("{*}tblGrid/{*}gridCol")]
assert len(widths) == 3 and abs(widths[1]-widths[2]) <= 2 and 1.9 < widths[0]/widths[1] < 2.1, widths
rows = table.findall("{*}tr")
assert len(rows) == 102 and rows[0].find("{*}trPr/{*}tblHeader") is not None
height = rows[2].find("{*}trPr/{*}trHeight")
assert height is not None and height.get(ns+"val") == "1440" and height.get(ns+"hRule") == "atLeast"
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[1]+".pdf"))
text = ["".join(v for v in page if isinstance(v, str)) for page in pages]
detail = [page for page in text if "明細" in page]
assert len(detail) > 1 and all(page.count("品目総額") == 1 for page in detail)
assert "明細102" in detail[-1] and "えんぴつ" in detail[0]
print("Verified DOCX table widths, row height and repeated headers on", len(detail), "pages")
CHECK_WORD
                    if [[ -n ${WXELE_EDITED_TABLE_DIR:-} ]]; then
                        (set -C
                         cat "$target" >"$WXELE_EDITED_TABLE_DIR/returned-${book##*.}.docx")
                    fi
                )
            fi
            # Paste across processes so this also tests the native HTML clipboard.
            (
                target="$scratch/return.xlsx"
                # Distinguish the pasted reading from the original in the PDF.
                python3 - "$scratch/table.xlsx" "$target" <<'RETURN_BOOK'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], "w") as dst:
    for entry in src.infolist():
        data = src.read(entry)
        if entry.filename == "xl/worksheets/wxele-sheet1.xml":
            data = data.replace("えんぴつ".encode(), "もとのよみ".encode())
            data = data.replace(b"</cols>", b'<col min="5" max="5" width="20" customWidth="1"/></cols>')
        if entry.filename == "xl/styles.xml":
            data = data.replace(b"FF346699", b"FF808080")
        dst.writestr(entry, data)
RETURN_BOOK
                launch "$target" 挿入
                trap 'kill "$app" 2>/dev/null || true; wait "$app" || true' EXIT
                xdotool key --delay 130 ctrl+Home Right Right Right ctrl+v
                sleep 1
                save_changed_workbook "$target"
                "$binary" --export-print "$target" "$scratch/return.pdf"
                python3 - "$target" "$scratch/return.pdf" <<'CHECK_XLSX'
from pathlib import Path
import runpy
import sys, zipfile
from xml.etree import ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
    styles = ET.fromstring(z.read("xl/styles.xml"))
    strings = ET.fromstring(z.read("xl/sharedStrings.xml")) if "xl/sharedStrings.xml" in z.namelist() else []
def style_at(address):
    cell = sheet.find(f".//{{*}}c[@r='{address}']")
    return styles.find("{*}cellXfs")[int(cell.get("s", "0"))]
border = styles.find("{*}borders")[int(style_at("G1").get("borderId", "0"))]
edge = border.find("{*}bottom")
assert edge.get("style") == "double", ET.tostring(border)
assert edge.find("{*}color").get("rgb", "").upper().endswith("346699")
for column, vertical in zip("EFG", ["top", "center", "bottom"]):
    xf = style_at(column + "3")
    alignment = xf.find("{*}alignment")
    actual = alignment.get("vertical", "bottom") if alignment is not None else "bottom"
    assert actual == vertical, (column, ET.tostring(xf))
print("Verified double border and vertical alignment in saved XLSX")
def value(cell):
    if cell.get("t") == "s":
        return "".join(strings[int(cell.findtext("{*}v"))].itertext())
    return "".join(cell.itertext())
cells = {cell.get("r"): value(cell) for cell in sheet.findall(".//{*}c")}
assert sheet.find(".//{*}mergeCell[@ref='E1:F1']") is not None
assert cells["E1"] == "品目" and cells["G1"] == "総額"
row = next(key[1:] for key, text in cells.items() if key.startswith("E") and text == "東京支店")
assert cells["G" + row] == "015"
assert cells["G" + str(int(row) + 1)] == "024"
assert "明細102" in [v for k, v in cells.items() if k.startswith("E")]
item = sheet.find(".//{*}c[@r='E2']")
rich = strings[int(item.findtext("{*}v"))] if item.get("t") == "s" else item.find("{*}is")
phonetic = rich.find("{*}rPh")
assert phonetic is not None, ET.tostring(rich, encoding="unicode")
assert (phonetic.get("sb"), phonetic.get("eb"), phonetic.findtext("{*}t")) == ("2", "4", "えんぴつ")
pen = next((run for run in rich.findall("{*}r") if run.findtext("{*}t") == "筆"), None)
assert pen is not None, ET.tostring(rich, encoding="unicode")
assert pen.find("{*}rPr/{*}i") is not None, ET.tostring(pen, encoding="unicode")
assert pen.find("{*}rPr/{*}color").get("rgb", "").upper().endswith("CC3322")
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[2]))
printed = ["".join(op for op in page if isinstance(op, str)) for page in pages]
assert any("えんぴつ" in page and "鉛筆" in page for page in printed), [p[:140] for p in printed]
assert sum(page.count(b"0.20392157 0.4 0.6 RG") for page in pages) >= 2
print("Verified printed reading from the pasted table")
print("Verified ruby after emoji and italic red text in E2")
print("Verified Word table pasted into saved XLSX")
CHECK_XLSX
                if [[ $2 == grow && -n ${WXELE_EDITED_TABLE_DIR:-} ]]; then
                    (set -C
                     cat "$target" >"$WXELE_EDITED_TABLE_DIR/returned-${book##*.}.xlsx")
                fi
                if [[ $2 == grow ]]; then
                    # Normal paste left the original column widths alone. Apply
                    # widths at E1, then heights at row 4, through Paste Special.
                    xdotool key --delay 160 ctrl+Home Right Right Right ctrl+alt+v
                    xdotool key --delay 160 Down Return sleep .5
                    xdotool key --delay 160 ctrl+Home Down Down Down ctrl+alt+v
                    xdotool key --delay 160 Down Down Return sleep .5
                    save_changed_workbook "$target"
                    python3 - "$target" <<'CHECK_SIZES'
import sys, zipfile
from xml.etree import ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    sheet = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
widths = {i: float(c.get("width")) for c in sheet.findall("./{*}cols/{*}col")
          for i in range(int(c.get("min")), int(c.get("max")) + 1)}
assert all(i in widths for i in (5, 6, 7)), widths
assert abs(widths[6] - widths[7]) < 0.5 and 1.9 < widths[5] / widths[6] < 2.1, widths
for row in ("3", "6"):
    element = sheet.find(f".//{{*}}row[@r='{row}']")
    assert float(element.get("ht", "0")) == 72, (row, element.attrib)
assert sheet.findtext(".//{*}c[@r='C2']/{*}f") == "B2*120"
print("Verified separate column and row paste from Word", widths)
CHECK_SIZES
                    if [[ -n ${WXELE_EDITED_TABLE_DIR:-} ]]; then
                        (set -C
                         cat "$target" >"$WXELE_EDITED_TABLE_DIR/sized-${book##*.}.xlsx")
                    fi
                fi
            )
            xdotool windowfocus --sync "$window"
        fi
        check_jump 289 明細102
        printf '最終明細102' | xclip -selection clipboard -silent 2>/dev/null
        xdotool key ctrl+v
        sleep .6
        if [[ $MULTILINE == yes ]]; then
            printf '最終明細102\t1\t102\r\n追加明細103\t2\t206\r\n"追加明細104\r\n港区"\t"3\t個"\t0312' | xclip -selection clipboard -silent 2>/dev/null
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .9
            if [[ $EDIT_PARTS == yes ]]; then
                # Advance two rows to the multiline address. The final heading
                # control moves within the cell, Tab still moves between cells.
                xdotool key --delay 400 Tab Tab Tab Tab Tab Tab
                sleep .6
                check_jump 525 港区
                printf '港区芝' | xclip -selection clipboard -silent 2>/dev/null
                xdotool key ctrl+v sleep .5 key Tab sleep .6
                check_jump 525 個
                printf '箱' | xclip -selection clipboard -silent 2>/dev/null
                xdotool key ctrl+v sleep .6
            fi
        elif [[ $GROW_TABLE == yes ]]; then
            printf '最終明細102\t1\t102\n追加明細103\t2\t206\n追加明細104\t3\t0312' | xclip -selection clipboard -silent 2>/dev/null
            xdotool mousemove --window "$window" 352 206 sleep .3 click 1 sleep .9
        elif [[ $APPEND_ROW == yes ]]; then
            xdotool key --delay 400 Tab Tab Tab
            sleep .6
            printf '追加明細103' | xclip -selection clipboard -silent 2>/dev/null
            xdotool key ctrl+v sleep .5 key Tab sleep .4 key 2 sleep .4 key Tab sleep .4
            xdotool type --delay 100 '206'
            sleep .6
        fi
        save_changed_workbook "$book"
        "$binary" --inspect "$book" | python3 -c '
import json, os, sys
rows = [p["text"] for p in json.load(sys.stdin)["content"]["Text"]]
assert rows.count("最終明細102") == 1 and "明細102" not in rows, rows[-12:]
assert "明細101" in rows and "😀鉛筆" in rows
if os.environ["PASTE_PARAGRAPHS"] == "yes":
    i = rows.index("東京支店")
    assert rows[i:i+7] == ["東京支店", "芝公園\n本館", "3", "015", "大阪支店", "4", "024"], rows[i:i+7]
    assert rows[i-3] == "明細004" and rows[i+7] == "明細007"
elif os.environ["PARAGRAPHS"] == "yes":
    i = rows.index("明細005")
    assert rows[i+1] == "港区芝" and "港区" not in rows
if os.environ["APPEND_ROW"] == "yes":
    assert "品目" in rows and "総額" in rows and "不正" not in rows
    start = rows.index("東京支店")
    assert rows[start:start+6] == ["東京支店", "3", "015", "大阪支店", "4", "024"]
    assert rows[start-3] == "明細004" and rows[start+6] == "明細007"
    i = rows.index("最終明細102")
    print("Last table cells", rows[i:i+6])
    assert rows[i:i+6] == ["最終明細102", "1", "102", "追加明細103", "2", "206"]
    if os.environ["EDIT_PARTS"] == "yes":
        assert rows[i+6:i+9] == ["追加明細104\n港区芝", "3\t箱", "0312"], rows[i:i+9]
    elif os.environ["MULTILINE"] == "yes":
        assert rows[i+6:i+9] == ["追加明細104\n港区", "3\t個", "0312"], rows[i:i+9]
    elif os.environ["GROW_TABLE"] == "yes":
        assert rows[i+6:i+9] == ["追加明細104", "3", "0312"], rows[i:i+9]'
        "$binary" --export-print "$book" "$book.pdf"
    done
    export EXPANDED_TABLE=no
    if [[ ${2:-} == expanded ]]; then EXPANDED_TABLE=yes; fi
    python3 - "$scratch" <<'PY'
from pathlib import Path
import os, runpy, sys
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
def printed(name):
    return list(commands(Path(sys.argv[1]) / name))
edited = printed("edited.docx.pdf")
assert edited == printed("legacy.doc.pdf")
assert edited != printed("report.pdf")
if os.environ["RANGE_RUBY"] == "yes":
    import zipfile, xml.etree.ElementTree as ET
    with zipfile.ZipFile(Path(sys.argv[1]) / "edited.docx") as z:
        rows = ET.fromstring(z.read("word/document.xml")).findall(".//{*}tbl/{*}tr")
    ruby = rows[4].find(".//{*}ruby")
    assert ruby is not None
    assert "".join(t.text for t in ruby.findall(".//{*}rubyBase//{*}t")) == "鉛筆"
    assert ruby.findtext("{*}rt/{*}r/{*}t") == "えんぴつ"
    text = "".join(op for op in edited if isinstance(op, str))
    assert text.count("😀鉛筆えんぴつ") == 2 and "明細005" not in text
    print("DOCX and DOC range paste preserved partial ruby after emoji")
    sys.exit(0)
if os.environ["EXPANDED_TABLE"] == "yes":
    text = "".join(op for op in edited if isinstance(op, str))
    assert "東京支店115" in text and "明細1021102" in text
    assert text.count("😀鉛筆えんぴつ") == 1
    print("Expanded table edit matches after DOC and DOCX reload")
    sys.exit(0)
if os.environ["MODE"] == "pages" and os.environ.get("WIDEN_TABLE") == "yes":
    import zipfile, xml.etree.ElementTree as ET
    with zipfile.ZipFile(Path(sys.argv[1]) / "edited.docx") as z:
        table = ET.fromstring(z.read("word/document.xml")).find(".//{*}tbl")
    assert len(table.findall("{*}tblGrid/{*}gridCol")) == 5
    assert table.find("{*}tr/{*}tc/{*}tcPr/{*}gridSpan") is not None
    text = "".join(op for op in edited if isinstance(op, str))
    assert "担当甲" in text and "担当乙" in text and "明細102" in text
    print("Widened DOCX and DOC match after save and export")
    sys.exit(0)
assert "最終明細102" in "".join(op for op in edited if isinstance(op, str))
if os.environ["PARAGRAPHS"] == "yes":
    import zipfile, xml.etree.ElementTree as ET
    with zipfile.ZipFile(Path(sys.argv[1]) / "edited.docx") as z:
        rows = ET.fromstring(z.read("word/document.xml")).findall(".//{*}tbl/{*}tr")
    ps = rows[4].findall("{*}tc")[0].findall("{*}p")
    assert len(ps) == 2 and "right" in ps[1].find("{*}pPr/{*}jc").attrib.values()
    assert ps[1].find(".//{*}rPr/{*}b") is not None
    text = "".join(op for op in edited if isinstance(op, str))
    if os.environ["PASTE_PARAGRAPHS"] == "yes":
        assert len(ps[1].findall(".//{*}br")) == 1
        assert all(label in text for label in ("東京支店", "芝公園", "本館", "大阪支店"))
        assert "港区" not in text and "明細005" not in text
    else:
        assert "明細005" in text and "港区芝" in text
if os.environ["APPEND_ROW"] == "yes":
    text = "".join(op for op in edited if isinstance(op, str))
    assert all(label in text for label in ("追加明細103", "東京支店", "大阪支店"))
    if os.environ["GROW_TABLE"] == "yes":
        assert text.count("追加明細104") == 1 and "0312" in text
    assert "明細005" not in text and "明細006" not in text
    import zipfile, xml.etree.ElementTree as ET
    with zipfile.ZipFile(Path(sys.argv[1]) / "edited.docx") as z:
        rows = ET.fromstring(z.read("word/document.xml")).findall(".//{*}tbl/{*}tr")
        header = rows[0]
        if os.environ["MULTILINE"] == "yes":
            cells = rows[-1].findall("{*}tc")
            assert len(cells) == 3 and all(len(c.findall("{*}p")) == 1 for c in cells)
            assert len(cells[0].findall(".//{*}br")) == 1
            assert len(cells[1].findall(".//{*}tab")) == 1
            if os.environ["EDIT_PARTS"] == "yes":
                assert "港区芝" in text and "箱" in text
            else:
                assert "港区" in text and "個" in text
    assert header.find("{*}trPr/{*}tblHeader") is not None
    span = header.find("{*}tc/{*}tcPr/{*}gridSpan")
    assert span is not None and "2" in span.attrib.values()
    assert len(header.findall("{*}tc")) == 2
    pages = []
    for op in edited:
        if isinstance(op, tuple) and op[0] == "page":
            pages.append("")
        elif isinstance(op, str):
            pages[-1] += op
    details = [page for page in pages if "明細" in page]
    assert len(details) >= 2
    assert all(page.count("品目") == page.count("総額") == 1
               and page.index("品目") < page.index("総額") < page.index("明細")
               for page in details), details
    print("Verified merged header on", len(details), "detail pages")
    assert "不正" not in text and "隠れた値" not in text
print("Last row edited in DOCX and DOC with matching print output.")
PY
    if [[ -n ${WXELE_EDITED_TABLE_DIR:-} ]]; then
        prefix=edited-table
        if [[ $WIDEN_TABLE == yes ]]; then prefix=widened-table; fi
        if [[ $PARAGRAPHS == yes ]]; then prefix=paragraphs-table; fi
        if [[ $PASTE_PARAGRAPHS == yes ]]; then prefix=pasted-paragraphs-table; fi
        if [[ $APPEND_ROW == yes ]]; then prefix=appended-table; fi
        if [[ $GROW_TABLE == yes ]]; then prefix=grown-table; fi
        if [[ $MULTILINE == yes ]]; then prefix=multiline-table; fi
        if [[ $EDIT_PARTS == yes ]]; then prefix=edited-parts-table; fi
        (set -C
         cat "$scratch/edited.docx" >"$WXELE_EDITED_TABLE_DIR/$prefix.docx"
         cat "$TABLE_DOC" >"$WXELE_EDITED_TABLE_DIR/$prefix.doc")
    fi
fi
ISOLATED
