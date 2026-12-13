#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/monthly.xlsx"
if [[ ${2:-} == existing ]]; then
    cp examples/売上月報.xlsx "$book"
    "$binary" --open "$book" &
else
    export OUT="$book" PATH="$scratch:$PATH"
    cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$OUT"
PICKER
    chmod +x "$scratch/zenity"
    cp examples/売上集計.xlsx "$scratch/source.xlsx"
    "$binary" --open "$scratch/source.xlsx" --ribbon ファイル &
fi
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
if [[ ${2:-} != existing ]]; then
    xdotool mousemove --window "$window" 488 85
    sleep 0.3
    xdotool click 1
    sleep 1
    xdotool getwindowname "$window" | grep 売上月報
fi
xdotool key --delay 160 ctrl+Home Down Right
printf '3\t1200\n2\t800' | xclip -selection clipboard -i
sleep 0.4
xdotool key ctrl+v
sleep 0.8
xdotool key ctrl+s
for attempt in {1..60}; do
    sleep 0.15
    if [[ -s "$book" ]] && ! cmp -s "$book" examples/売上月報.xlsx; then break; fi
done
"$binary" --inspect "$book" >"$scratch/contents.json"
"$binary" --export-print "$book" "$scratch/report.pdf"
python3 - "$scratch" <<'PY'
import json, pathlib, runpy, sys, zipfile
import xml.etree.ElementTree as ET

root = pathlib.Path(sys.argv[1])
detail, summary = json.loads((root / "contents.json").read_text())["content"]["Sheets"]
assert detail["cells"]["D2"]["value"] == "3600"
assert detail["cells"]["D3"]["value"] == "1600"
assert summary["cells"]["B5"]["value"] == "33200", summary["cells"]["B5"]
assert summary["cells"]["C5"]["value"] == "33"
with zipfile.ZipFile(root / "monthly.xlsx") as archive:
    chart, = [key for key in archive.namelist() if key.startswith("xl/charts/") and key.endswith(".xml")]
    series = ET.fromstring(archive.read(chart)).find(".//{*}ser")
    values = [float(item.text) for item in series.findall(".//{*}val//{*}v")]
    assert values == [13200, 10000, 10000], values
pages = []
for command in runpy.run_path("scripts/compare-business-prints.py")["commands"](root / "report.pdf"):
    if isinstance(command, tuple) and command[0] == "page":
        pages.append("")
    elif isinstance(command, str):
        pages[-1] += command
assert len(pages) == 3, pages
for index, page in enumerate(pages[:2]):
    assert "日付数量単価金額" in page and "#" not in page, page
    assert page.count("2026/04/") == 15
    for day in range(1 + 15 * index, 16 + 15 * index):
        assert f"2026/04/{day:02}" in page
assert "月合計33,20033" in pages[2] and "旬別売上" in pages[2], pages[2]
print("Monthly sales: pasted details, chart cache, totals and three printed pages verified.")
PY
ISOLATED
