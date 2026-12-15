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
python3 scripts/table_sales_fixture.py create "$book" "${2:-sort}"
if [[ ${3:-} == combo ]]; then
    python3 - "$book" <<'PY'
from pathlib import Path
import re, sys, zipfile
book = Path(sys.argv[1])
tmp = book.with_suffix(".tmp")
with zipfile.ZipFile(book) as src, zipfile.ZipFile(tmp, "x") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/charts/wxele-chart0-0.xml":
            xml = data.decode()
            last = re.findall("<c:ser>.*?</c:ser>", xml, re.S)[-1]
            line = ('<c:lineChart><c:grouping val="standard"/>' + last +
                    '<c:axId val="10"/><c:axId val="20"/></c:lineChart>')
            data = xml.replace(last, "").replace("</c:barChart>", "</c:barChart>" + line).encode()
        dst.writestr(name, data)
tmp.replace(book)
PY
elif [[ -n ${3:-} ]]; then python3 scripts/table_numeric_chart.py create "$book" "$3" "$2"; fi
"$1" --open "$book" --ribbon データ &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 850
sleep 1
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
    xdotool type --delay 100 Sales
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
if [[ ${3:-} == combo ]]; then
    python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as src:
    chart = ET.fromstring(src.read("xl/charts/wxele-chart0-0.xml"))
for group, ids in [("barChart", ["0", "1"]), ("lineChart", ["2"])]:
    node = chart.find(".//{*}" + group)
    assert [a.get("val") for a in node.findall("{*}axId")] == ["10", "20"]
    assert [s.find("{*}idx").get("val") for s in node.findall("{*}ser")] == ids
PY
elif [[ -n ${3:-} ]]; then
    python3 scripts/table_numeric_chart.py verify "$book" "$3" "$2" "$scratch/chart.pdf"
    exit 0
fi
python3 - "$scratch/sales.pdf" "${2:-sort}" <<'PY'
import pathlib, runpy, sys
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
text = ''.join(s for s in commands(pathlib.Path(sys.argv[1])) if isinstance(s, str))
total = {"paste": "13900", "append": "13000", "unique": "8600"}.get(sys.argv[2], "12600")
chart = ''.join(s for s in commands(pathlib.Path(sys.argv[1]).with_name("chart.pdf")) if isinstance(s, str))
print("Printed chart:", chart)
assert "販売実績" not in chart and "日本語" in chart and "Tiếng Việt" in chart
assert ("中文" in chart) == (sys.argv[2] != "unique")
if sys.argv[2] == "paste":
    assert "東京" in chart and "Việt 🦀" in chart
elif sys.argv[2] == "append":
    assert "Sales" in chart
print("Printed cells:", text)
assert text.count("販売実績") == 1 and total in text.replace(",", "") and "999" not in text
PY
python3 scripts/table_sales_fixture.py verify "$book" "${2:-sort}"
# Preserve only verified workbooks when requested for cross-platform printing.
if [[ -n ${3:-} && $3 != combo ]]; then
    (set -C; cat "$book" >"$3")
fi
ISOLATED
