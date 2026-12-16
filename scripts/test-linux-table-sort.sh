#!/usr/bin/env bash
# A defined XLSX table must not absorb the adjoining column or its own totals.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/sales.xlsx"
trap 'if [[ -n ${app:-} ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi; rm -rf -- "$scratch"' EXIT
if [[ ${2:-} == saved-filter ]]; then
    python3 scripts/saved_filter_fixture.py create "$book" saved-filter
elif [[ ${2:-} == cleared-unique ]]; then
    python3 - "$book" <<'PY'
import sys, zipfile
with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], "x") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            data = data.replace(b'<c r="B3" s="2"><v>5</v>', b'<c r="B3" s="2"><v>3</v>')
            for row in range(2, 5):
                end = data.index(b"</row>", data.index(f'<row r="{row}"'.encode()))
                data = data[:end] + f'<c r="E{row}"><v>{900 + row}</v></c>'.encode() + data[end:]
            data = data.replace(b"</sheetData>", b'</sheetData><autoFilter ref="A1:D4"/>')
            data = data.replace(b'A1:D5', b'A1:E5')
        dst.writestr(name, data)
PY
else
    python3 scripts/table_sales_fixture.py create "$book" "${2:-sort}"
fi
if [[ ${2:-} == saved-filter || ${2:-} == cleared-unique ]]; then
    python3 - "$book" <<'PY'
import io, sys, zipfile
from pathlib import Path
path = Path(sys.argv[1])
ns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
with zipfile.ZipFile(io.BytesIO(path.read_bytes())) as src, zipfile.ZipFile(path, "w") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            links = (f'<hyperlinks xmlns:r="{ns}"><hyperlink ref="A2" location="G2"/>'
                     '<hyperlink ref="A3" location="G3"/>'
                     '<hyperlink ref="A4" r:id="record4" tooltip="詳細"/></hyperlinks>')
            data = data.replace(b"<pageMargins", links.encode() + b"<pageMargins")
            assert b"record4" in data
        dst.writestr(name, data)
    dst.writestr("xl/worksheets/_rels/wxele-sheet1.xml.rels",
                 '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                 f'<Relationship Id="record4" Type="{ns}/hyperlink" TargetMode="External" '
                 'Target="https://example.invalid/item/4"/></Relationships>')
PY
fi
if [[ ${3:-} =~ ^(combo|hierarchy|ordinal)$ ]]; then
    python3 -B scripts/table_combo_chart.py create "$book" "$3"
elif [[ -n ${3:-} ]]; then python3 scripts/table_numeric_chart.py create "$book" "$3" "$2"; fi
"$1" --open "$book" --ribbon データ &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 850
sleep 1
verify_record_links() {
    python3 - "$book" "$1" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml"))
    rels = ET.fromstring(book.read("xl/worksheets/_rels/wxele-sheet1.xml.rels"))
links = {link.get("ref"): link for link in sheet.findall(".//{*}hyperlink")}
target = "A2" if sys.argv[2] == "saved-filter" else "A3"
assert set(links) == ({"A2", "A3", "A4"} if target == "A2" else {"A2", "A3"}), links
external = links[target]
rid = external.get("{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id")
assert external.get("tooltip") == "詳細" and rid, external.attrib
assert any(r.get("Id") == rid and r.get("Target") == "https://example.invalid/item/4"
           and r.get("TargetMode") == "External" for r in rels)
assert links["A4" if target == "A2" else "A2"].get("location") == "G2"
if target == "A2":
    assert links["A3"].get("location") == "G3"
print("Record hyperlinks verified", sys.argv[2])
PY
}
if [[ ${2:-} == saved-filter ]]; then
    # Sort on quantity from B2. Hidden row 3 must not move into row 4.
    xdotool key --delay 160 ctrl+Home Right Down
    xdotool mousemove --window "$window" 273 63 sleep .3 click 1 sleep .7
    xdotool key ctrl+z sleep .6 key ctrl+y sleep .6
    save_changed_workbook "$book"
    verify_record_links "$2"
    "$1" --export-print "$book" "$scratch/sales.pdf" | grep '^1 pages,'
    python3 -B - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read('xl/worksheets/wxele-sheet1.xml'))
cells = {c.get('r'): ''.join(c.itertext()) for c in sheet.findall('.//{*}c')}
assert sheet.find('{*}autoFilter').get('ref') == "A1:D4"
assert sorted(v.get('val') for v in sheet.findall('.//{*}filter')) == ["2", "3"]
assert [r.get('r') for r in sheet.findall('.//{*}row') if r.get('hidden') in ('1', 'true')] == ["3"]
for row, expected in enumerate([
    ("商品", "数量", "単価", "金額"),
    ("Tiếng Việt", "2", "2500", "B2*C25000"),
    ("中文 / 한국어", "5", "800", "B3*C34000"),
    ("日本語 🦀", "3", "1200", "B4*C43600"),
    ("合計", "SUM(B2:B4)10", "", "SUM(D2:D4)12600"),
], 1):
    actual = tuple(cells.get(f"{col}{row}", "") for col in "ABCD")
    assert actual == expected, (row, actual, expected)
print("Saved filter sort preserved excluded row, formulas, header and total")
PY
    exit 0
fi
if [[ ${2:-} == cleared-unique ]]; then
    xdotool key --delay 160 ctrl+Home Right Down
    xdotool mousemove --window "$window" 393 49 click 1 sleep .3 key b sleep .4
    xdotool mousemove --window "$window" 683 60 sleep .3 click 1 sleep .7
    xdotool key ctrl+z sleep .6 key ctrl+y sleep .6
    save_changed_workbook "$book"
    verify_record_links "$2"
    "$1" --export-print "$book" "$scratch/sales.pdf" | grep '^1 pages,'
    python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml"))
assert sheet.find("{*}autoFilter").get("ref") == "A1:D4"
cells = {c.get("r"): "".join(c.itertext()) for c in sheet.findall(".//{*}c")}
for r in range(2, 5):
    assert cells.get(f"E{r}") == str(900 + r), cells
assert cells["A1"] == "商品" and cells["A2"] == "日本語 🦀"
assert cells["A3"] == "Tiếng Việt" and cells["D3"] == "B3*C35000"
assert all(not cells.get(c + "4") for c in "ABCD")
assert cells["A5"] == "合計" and cells["D5"] == "SUM(D2:D4)8600"
print("Duplicate removal kept the unfiltered worksheet boundary and neighboring IDs")
PY
    exit 0
fi
# Explicitly enabling headers must not skip the first record a second time.
if [[ ${2:-} == header ]]; then
    xdotool mousemove --window "$window" 357 71 sleep .3 click 1 sleep .5
fi
# Click a unit price, then Ascending.
xdotool mousemove --window "$window" 393 225 sleep .3 click 1 sleep .6
if [[ ${2:-} == paste ]]; then
    xdotool key --delay 150 ctrl+Home Down Down Down Down
    # The second new quantity exceeds the table's limit. Neither row may be added.
    printf '東京\t4\t100\n大阪\t11\t150' | xclip -selection clipboard -in
    sleep .4
    xdotool key ctrl+v sleep .9 key ctrl+c sleep .5
    copied=$(timeout 4 xclip -selection clipboard -o)
    echo "After rejected paste: $copied"
    test "$copied" = "販売実績"
    printf '東京\t4\t100\nViệt 🦀\t6\t150' | xclip -selection clipboard -in
    sleep .4
    xdotool key ctrl+v sleep .9 key ctrl+z sleep .6 key ctrl+y sleep .6
elif [[ ${2:-} == append ]]; then
    # Enter the last price, then Tab across the formula column to a new record.
    xdotool key --delay 160 ctrl+Home Down Down Down Right Right
    xdotool type --delay 100 2500
    xdotool key --delay 350 Tab Tab
    sleep .6
    xdotool type --delay 100 sales
    xdotool key Tab sleep .4 key 4 sleep .3 key Tab sleep .4
    xdotool type --delay 90 100
    xdotool key Return sleep .6
elif [[ ${2:-} == unique ]]; then
    xdotool mousemove --window "$window" 393 49 click 1 sleep .3 key b sleep .4
    xdotool mousemove --window "$window" 683 60 sleep .3 click 1 sleep .7
    xdotool key ctrl+z sleep .6 key ctrl+y sleep .6
else
    xdotool mousemove --window "$window" 273 63 sleep .3 click 1 sleep .7
fi
save_changed_workbook "$book"
"$1" --export-print "$book" "$scratch/sales.pdf" | grep '^1 pages,'
"$1" --export-print "$book" "$scratch/chart.pdf" --chart 1 | grep '^1 pages,'
if [[ ${3:-} =~ ^(combo|hierarchy|ordinal)$ ]]; then
    python3 -B scripts/table_combo_chart.py verify "$book" "$2" "$scratch/chart.pdf" "$3"

elif [[ -n ${3:-} ]]; then
    python3 scripts/table_numeric_chart.py verify "$book" "$3" "$2" "$scratch/chart.pdf"
    exit 0
fi
python3 - "$scratch/sales.pdf" "${2:-sort}" "${3:-}" <<'PY'
import pathlib, runpy, sys
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
text = ''.join(s for s in commands(pathlib.Path(sys.argv[1])) if isinstance(s, str))
total = {"paste": "13900", "append": "13000", "unique": "8600"}.get(sys.argv[2], "12600")
chart = ''.join(s for s in commands(pathlib.Path(sys.argv[1]).with_name("chart.pdf")) if isinstance(s, str))
print("Printed chart:", chart)
if sys.argv[3] != "ordinal":
    assert "販売実績" not in chart and "日本語" in chart and "Tiếng Việt" in chart
    assert ("中文" in chart) == (sys.argv[2] != "unique")
    if sys.argv[2] == "paste":
        assert "東京" in chart and "Việt 🦀" in chart
    elif sys.argv[2] == "append":
        assert "sales" in chart
print("Printed cells:", text)
assert text.count("販売実績") == 1 and total in text.replace(",", "") and "999" not in text
PY
if [[ ! ${3:-} =~ ^(combo|hierarchy|ordinal)$ ]]; then python3 scripts/table_sales_fixture.py verify "$book" "${2:-sort}"; fi
# Preserve only verified workbooks when requested for cross-platform printing.
if [[ ${3:-} =~ ^(combo|hierarchy|ordinal)$ && -n ${WXELE_CHART_OUTPUT:-} ]]; then
    (set -C; cat "$book" >"$WXELE_CHART_OUTPUT/$3-$2.xlsx")
fi
ISOLATED
