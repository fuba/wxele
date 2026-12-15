#!/usr/bin/env bash
set -euo pipefail
for scope in sheet workbook sheet-header workbook-header monthly matching-title; do
export WXELE_TEST_SCOPE="$scope"
xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '地域,金額\n大阪,500\n東京,1000\n大阪,900\n東京,3000\n' >"$scratch/input.csv"
# Automate the output path only; all filtering and file writes use Wxele.
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.pdf) echo "$TABLE_TEST_OUTPUT/result.pdf"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
if [[ $WXELE_TEST_SCOPE == monthly ]]; then
    "$1" --open examples/売上月報.xlsx --ribbon データ &
elif [[ $WXELE_TEST_SCOPE == matching-title ]]; then
    python3 -B - "$scratch" <<'PYTHON'
from pathlib import Path
import sys, zipfile
sys.path.insert(0, "scripts")
import column_filter_fixture
root = Path(sys.argv[1])
column_filter_fixture.create(root / "sales.xlsx", "save-report")
names = ("""<definedNames>
<definedName name="_xlnm.Print_Titles" localSheetId="0">売上集計!$1:$4</definedName>
<definedName name="_xlnm.Print_Area" localSheetId="0">売上集計!$A$1:$D$4,売上集計!$A$5:$D$8</definedName>
</definedNames>""").encode()
with zipfile.ZipFile(root / "sales.xlsx") as src, zipfile.ZipFile(root / "report.xlsx", "w") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/workbook.xml":
            data = data.replace(b"<calcPr", names + b"<calcPr")
        if name == "xl/worksheets/wxele-sheet1.xml":
            data = data.replace("4月売上".encode(), "東京".encode())
        dst.writestr(name, data)
PYTHON
    "$1" --open "$scratch/report.xlsx" --ribbon ホーム &
else
    "$1" --open "$scratch/input.csv" --ribbon ホーム &
fi
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1522 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click "${3:-1}"
    sleep 0.45
}
choose() {
    click "$1" 199 3
    click "$(($1 + 55))" 322
    click "$(($1 + 55))" "$((220 + 34 * $2))"
}
if [[ $WXELE_TEST_SCOPE == monthly ]]; then
    # The first 15 days end at a manual page break. Keep April 16-30.
    click 525 51
    printf '@A>=46128' | xclip -selection clipboard
    sleep .3
    xdotool key ctrl+v
    sleep .4
    click 614 60
elif [[ $WXELE_TEST_SCOPE == matching-title ]]; then
    xdotool key --delay 220 ctrl+Home alt+Down End Return
    sleep .6
else
    choose 85 7
fi
if [[ $WXELE_TEST_SCOPE == *-header ]]; then
    click 745 16
    click 395 78
    printf '地域,金額\n' >"$scratch/expected.csv"
fi
click 238 16
if [[ $WXELE_TEST_SCOPE == workbook* ]]; then
    click 1461 55
    click 1461 117
fi
click 1194 85
for i in {1..30}; do
    if test -s "$scratch/result.pdf"; then break; fi
    sleep 0.1
done
test -s "$scratch/result.pdf"
if [[ $WXELE_TEST_SCOPE == monthly ]]; then
    "$1" --export-print examples/売上月報.xlsx "$scratch/full.pdf"
    python3 - "$scratch" <<'PYTHON'
from pathlib import Path
import runpy, sys
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
root = Path(sys.argv[1])
full, actual = pages(root / "full.pdf"), pages(root / "result.pdf")
print("Monthly detail pages after filtering:", len(actual))
if len(full) != 3 or actual != [full[1]]:
    raise ValueError("Expected only the second detail page, including its heading")
PYTHON
    exit 0
fi
if [[ $WXELE_TEST_SCOPE == matching-title ]]; then
    python3 - "$scratch/result.pdf" <<'PYTHON'
from pathlib import Path
import runpy, sys
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[1]))
assert len(pages) == 1, len(pages)
text = "".join(op for op in pages[0] if isinstance(op, str))
assert text.count("東京") == 3 and "大阪" not in text and "商品" in text, text
print("Matching title and two detail rows on one page:", text)
PYTHON
    exit 0
fi
printf '東京,1000\n東京,3000\n' >>"$scratch/expected.csv"
"$1" --export "$scratch/expected.csv" "$scratch/expected.pdf"
cmp "$scratch/result.pdf" "$scratch/expected.pdf"
echo "Filtered $WXELE_TEST_SCOPE export matches the two-record PDF byte for byte."
ISOLATED
done
