#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
period=${2:-2026-12}
if [[ $period == offline ]]; then
    export WXELE_TEST_OFFLINE_PRICES=1
    period=existing
    set -- "$binary" existing
fi
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/monthly.xlsx"
if [[ ${2:-} == existing ]]; then
    # A normal formula can carry an explicit type. Exercise both encodings
    # within one workbook, including references from the summary sheet.
    python3 - "$book" <<'PY'
import os, re, sys, zipfile
offline = os.getenv("WXELE_TEST_OFFLINE_PRICES") == "1"
rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
link = "externalLinks/externalLink1.xml"
with zipfile.ZipFile("examples/売上月報.xlsx") as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
    for path in src.namelist():
        data = src.read(path)
        if path.startswith("xl/worksheets/") and path.endswith(".xml"):
            data = re.sub(rb'<f>', b'<f t="normal">', data, count=1)
            # Put the master after its follower to exercise negative offsets.
            data = data.replace(b'<f>B3*C3</f>', b'<f t="shared" si="1"/>')
            data = data.replace(b'<f>B4*C4</f>',
                                b'<f t="shared" si="1" ref="D3:D4">_xlfn.IFNA(B4*$C4,0)</f>')
        if offline:
            if path == "xl/workbook.xml":
                data = data.replace(b"</sheets>", b'</sheets><externalReferences><externalReference r:id="prices"/></externalReferences>')
            elif path == "xl/_rels/workbook.xml.rels":
                data = data.replace(b"</Relationships>", f'<Relationship Id="prices" Type="{rel}/externalLink" Target="{link}"/></Relationships>'.encode())
            elif path == "[Content_Types].xml":
                data = data.replace(b"</Types>", f'<Override PartName="/xl/{link}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/></Types>'.encode())
            elif path == "xl/worksheets/wxele-sheet1.xml":
                # The stored total is stale. Only the embedded price and the
                # locally edited quantity can produce the new amount.
                data = data.replace(b'>B2*C2</f>', b'>B2*[1]Prices!$B9</f>')
                data = data.replace(b'<f>B6*C6</f><v>1000</v>',
                                    b'<f>B6*SUM([1]Prices!B6:B7)</f><v>1</v>')
                data = data.replace(b'<f>B7*C7</f><v>1000</v>',
                                    b'<f>B7*VLOOKUP("P03",[1]Prices!A6:B8,2,FALSE)</f><v>1</v>')
                data = data.replace(b'<f>B8*C8</f><v>1000</v>',
                                    b'<f>B8*_xlfn.XLOOKUP("P03",[1]Prices!A6:A8,[1]Prices!B6:B8)</f><v>1</v>')
                for row,formula in [(4,'<f t="shared" si="2" ref="C4:C5">[1]Prices!$B2</f>'),(5,'<f t="shared" si="2"/>')]:
                    tag = f'<c r="C{row}" s="4">'.encode()
                    assert tag in data
                    data = data.replace(tag, tag + formula.encode())
        dst.writestr(path, data)
    if offline:
        rows = "".join(
            f'<row r="{r}"><cell r="A{r}" t="str"><v>P0{r-5}</v></cell>'
            f'<cell r="B{r}"><v>{price}</v></cell></row>'
            for r,price in enumerate([450,550,1000,1200],6)
        )
        dst.writestr("xl/"+link,
            f'<externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{rel}">'
            f'<externalBook r:id="rId1"><sheetNames><sheetName val="Prices"/></sheetNames>'
            f'<sheetDataSet><sheetData sheetId="0">{rows}</sheetData></sheetDataSet></externalBook></externalLink>')
        dst.writestr("xl/externalLinks/_rels/externalLink1.xml.rels", f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/externalLinkPath" Target="offline-prices.xlsx" TargetMode="External"/></Relationships>')
PY
    cp "$book" "$scratch/before.xlsx"
    "$binary" --open "$book" &
else
    export OUT="$book" PATH="$scratch:$PATH"
    cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$OUT"
PICKER
    chmod +x "$scratch/zenity"
    if [[ $period == 2026-04 ]]; then
        cp examples/売上月報.xlsx "$scratch/source.xlsx"
        "$binary" --open "$scratch/source.xlsx" --ribbon ファイル &
    else
        printf "%s\n" "$period" >"$scratch/source.csv"
        "$binary" --open "$scratch/source.csv" --ribbon ファイル &
    fi
fi
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
if [[ ${2:-} != existing ]]; then
    if [[ $period == 2026-04 ]]; then
        xdotool key --delay 160 ctrl+Home Down
        sleep 0.4
    fi
    xdotool mousemove --window "$window" 488 85
    sleep 0.3
    xdotool click 1
    sleep 1
    xdotool getwindowname "$window" | grep 売上月報
fi
xdotool key --delay 160 ctrl+Home Down Right
if [[ $period == existing ]]; then
    printf '3\t1200\n2\t800' | xclip -selection clipboard -i
else
    python3 - "$period" <<'DATA' | xclip -selection clipboard -i
from calendar import monthrange
import sys
days = monthrange(*map(int, sys.argv[1].split("-")))[1]
print("\n".join(["3\t1200", "2\t800"] + ["0\t0"] * (days-3) + ["4\t500"]), end="")
DATA
fi
sleep 0.4
xdotool key ctrl+v
sleep 0.8
xdotool key ctrl+s
for attempt in {1..60}; do
    sleep 0.15
    if [[ -s "$book" ]] && ! cmp -s "$book" "$scratch/before.xlsx"; then break; fi
done
"$binary" --inspect "$book" >"$scratch/contents.json"
"$binary" --export-print "$book" "$scratch/report.pdf"
python3 - "$scratch" "$period" <<'PY'
import json, os, pathlib, runpy, sys, zipfile
import xml.etree.ElementTree as ET

root = pathlib.Path(sys.argv[1])
import calendar
existing = sys.argv[2] == "existing"
month = "2026/04" if existing else sys.argv[2].replace("-", "/")
days = calendar.monthrange(*map(int, month.split("/")))[1]
detail, summary = json.loads((root / "contents.json").read_text())["content"]["Sheets"]
assert detail["cells"]["D2"]["value"] == "3600"
assert detail["cells"]["D3"]["value"] == "1600"
assert summary["cells"]["B5"]["value"] == ("33200" if existing else "7200"), summary["cells"]["B5"]
assert summary["cells"]["C5"]["value"] == ("33" if existing else "9")
with zipfile.ZipFile(root / "monthly.xlsx") as archive:
    values = [13200, 10000, 10000] if existing else [5200, 0, 2000]
    # Read the serialized values directly. Reopening in Wxele can mask stale caches.
    sheets = [ET.fromstring(archive.read(name)) for name in sorted(archive.namelist())
              if name.startswith("xl/worksheets/") and name.endswith(".xml")]
    assert len(sheets) == 2
    if os.getenv("WXELE_TEST_OFFLINE_PRICES") == "1":
        assert b"offline-prices.xlsx" in archive.read("xl/externalLinks/_rels/externalLink1.xml.rels")
        assert b"Prices" in archive.read("xl/externalLinks/externalLink1.xml")
        assert sheets[0].find(".//{*}c[@r='D2']/{*}f").text == "B2*[1]Prices!$B9"
        assert b"<v>1200</v>" in archive.read("xl/externalLinks/externalLink1.xml")
        for row, expected in [(6,'B6*SUM([1]Prices!B6:B7)'),
                              (7,'B7*VLOOKUP("P03",[1]Prices!A6:B8,2,FALSE)'),
                              (8,'B8*_xlfn.XLOOKUP("P03",[1]Prices!A6:A8,[1]Prices!B6:B8)')]:
            cell = sheets[0].find(f".//{{*}}c[@r='D{row}']")
            assert cell.findtext("{*}f") == expected
            assert cell.findtext("{*}v") == "1000"
            assert detail["cells"][f"D{row}"]["value"] == "1000"
        for row in (4,5):
            cell = sheets[0].find(f".//{{*}}c[@r='C{row}']")
            assert cell.findtext("{*}f") == f"[1]Prices!$B{row-2}"
            assert cell.findtext("{*}v") == "1000"
            assert detail["cells"][f"D{row}"]["value"] == "1000"
    for sheet, expected in zip(sheets, [{"D2":3600, "D3":1600},
                                       {"B2":values[0], "C2":13 if existing else 5,
                                        "B5":sum(values), "C5":33 if existing else 9}], strict=True):
        for address, amount in expected.items():
            cell = sheet.find(f".//{{*}}c[@r='{address}']")
            formula = cell.find("{*}f")
            if existing and address in ("D2","B2"):
                assert formula.get("t") == "normal", (address, formula.attrib)
            if existing and address == "D3":
                assert formula.text == "_xlfn.IFNA(B3*$C3,0)", formula.text
                assert not {"t","si","ref"}.intersection(formula.attrib)
            value = cell.findtext("{*}v")
            assert float(value) == amount, (address, value, amount)
    chart, = [key for key in archive.namelist() if key.startswith("xl/charts/") and key.endswith(".xml")]
    series = ET.fromstring(archive.read(chart)).find(".//{*}ser")
    chart_values = [float(item.text) for item in series.findall(".//{*}val//{*}v")]
    assert chart_values == values, chart_values
pages = []
for command in runpy.run_path("scripts/compare-business-prints.py")["commands"](root / "report.pdf"):
    if isinstance(command, tuple) and command[0] == "page":
        pages.append("")
    elif isinstance(command, str):
        pages[-1] += command
assert len(pages) == 3, pages
for index, page in enumerate(pages[:2]):
    assert "日付数量単価金額" in page and "#" not in page, page
    last = 15 if index == 0 else days
    assert page.count(month + "/") == last - 15 * index, page
    for day in range(1 + 15 * index, last + 1):
        assert f"{month}/{day:02}" in page
assert ("月合計33,20033" if existing else "月合計7,2009") in pages[2] and "旬別売上" in pages[2], pages[2]
print("Monthly sales: pasted details, formula and chart caches, totals and three printed pages verified.")
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
