#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
period=${2:-2026-12}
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
    if [[ -s "$book" ]] && ! cmp -s "$book" examples/売上月報.xlsx; then break; fi
done
"$binary" --inspect "$book" >"$scratch/contents.json"
"$binary" --export-print "$book" "$scratch/report.pdf"
python3 - "$scratch" "$period" <<'PY'
import json, pathlib, runpy, sys, zipfile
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
    chart, = [key for key in archive.namelist() if key.startswith("xl/charts/") and key.endswith(".xml")]
    series = ET.fromstring(archive.read(chart)).find(".//{*}ser")
    values = [float(item.text) for item in series.findall(".//{*}val//{*}v")]
    assert values == ([13200, 10000, 10000] if existing else [5200, 0, 2000]), values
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
print("Monthly sales: pasted details, chart cache, totals and three printed pages verified.")
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
