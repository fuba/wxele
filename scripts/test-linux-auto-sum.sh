#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.xlsx"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
printf '商品,数量,金額\n鉛筆,2,300\n手帳,3,750\n' >"$scratch/input.csv"
book="$scratch/input.csv"
if [[ ${2:-} == separated ]]; then
    printf '商品,数量,単位,金額\n鉛筆,2,本,300\n手帳,3,冊,750\n合計,,税込,\n' >"$book"
fi
if [[ ${2:-} == saved-filter || ${2:-} == filtered-tail ]]; then
    book="$scratch/filtered.xlsx"
    python3 -B scripts/saved_filter_fixture.py create "$book" "$2"
fi
if [[ ${2:-} == counta-* ]]; then
    book="$scratch/filtered.xlsx"
    if [[ $2 == counta-table ]]; then
        python3 -B scripts/table_sales_fixture.py create "$scratch/source.xlsx" sort
    else
        python3 -B scripts/saved_filter_fixture.py create "$scratch/source.xlsx" filtered-tail
    fi
    python3 - "$scratch/source.xlsx" "$book" "$2" <<'PY'
import re, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], "w") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            data, n = re.subn(rb'<c r="A5"[^>]*>.*?</c>', b'', data)
            assert n == 1
            if sys.argv[3] == "counta-table":
                data, n = re.subn(rb'<c r="A4"[^>]*>.*?</c>', b'', data)
                assert n == 1
            if sys.argv[3] in ("counta-cleared", "counta-below"):
                data = re.sub(rb'<filterColumn .*?</filterColumn>', b'', data)
                data = data.replace(b'hidden="1"', b'hidden="0"')
        dst.writestr(name, data)
PY
fi
if [[ ${2:-} == stable-controls ]]; then
    book="$scratch/controls.xlsx"
    python3 - "$book" <<'PY'
import sys, zipfile
sheet = """<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>商品</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr" ph="1"><is><t>鉛筆</t>
<rPh sb="0" eb="2"><t>えんぴつ</t></rPh>
<phoneticPr fontId="0" type="Hiragana" alignment="center"/></is></c>
<c r="B2"><v>2</v></c><c r="C2"><v>300</v></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>手帳</t></is></c>
<c r="B3"><v>3</v></c><c r="C3"><v>750</v></c></row>
</sheetData>
<dataValidations count="1"><dataValidation type="list" sqref="B2:B3">
<formula1>"1,2,3"</formula1></dataValidation></dataValidations>
</worksheet>"""
with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
    for name in src.namelist():
        dst.writestr(name, sheet if name == "xl/worksheets/wxele-sheet1.xml" else src.read(name))
PY
fi
options=()
if [[ ${2:-} == fragmented-* ]]; then
    python3 - "$book" "$2" <<'PY'
from pathlib import Path
import sys
mode = sys.argv[2]
if mode == "fragmented-average":
    data = "East,10\nWest,999\n" * 255 + "East,266\n"
else:
    sign = -1 if mode == "fragmented-max" else 1
    data = f"East,{10 * sign}\nWest,{-999 * sign}\n" * 128
    data += "East,未定\nWest,999\n" * 127 + "East,未定\n"
Path(sys.argv[1]).write_text(data, encoding="utf8")
PY
    options=(--ribbon データ)
fi
"$binary" --open "$book" "${options[@]}" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
width=1460
xdotool windowsize --sync "$window" "$width" 940
# The right edge is independent of optional reading, note and validation buttons.
sum_x=$((width - 40))
aggregate_x=$((width - 126))
sleep 1
if [[ ${2:-} == separated ]]; then
    xdotool key --delay 170 ctrl+Home shift+Right shift+Right shift+Right shift+Down shift+Down alt+equal
    sleep .6
    xdotool key --delay 300 ctrl+z ctrl+y
    sleep .5
    xdotool key ctrl+s
    sleep 1
    "$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
    python3 - "$scratch/book.json" <<'CHECK_TOTALS'
import json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
for col, total in [("B", "5"), ("D", "1050")]:
    cell = cells[col + "4"]
    assert cell["input"] == f"=SUM({col}2:{col}3)" and cell["value"] == total, cell
assert cells["A4"]["input"] == "合計" and cells["C4"]["input"] == "税込"
print("Separated sums, labels and undo/redo verified after reopening")
CHECK_TOTALS
    if [[ -n ${WXELE_EDITED_TABLE_DIR:-} ]]; then
        (set -C; cat "$scratch/book.xlsx" >"$WXELE_EDITED_TABLE_DIR/separated-sums.xlsx")
    fi
    exit 0
fi
if [[ ${2:-} == fragmented-* ]]; then
    xdotool windowsize --sync "$window" 1280 720
    sleep .6
    xdotool mousemove --window "$window" 402 51 click 1
    sleep .4
    printf '@A=East' | xclip -selection clipboard
    xdotool key ctrl+v
    sleep .4
    xdotool mousemove --window "$window" 492 60 click 1
    sleep .6
    xdotool key --delay 220 ctrl+Home Right ctrl+shift+Down
    sleep .5
    xdotool mousemove --window "$window" 1154 120 click 1
    sleep .5
    case "$2" in
        fragmented-average) option=192 ;;
        fragmented-max) option=242 ;;
        fragmented-min) option=267 ;;
    esac
    xdotool mousemove --window "$window" 1154 "$((option - 47))" sleep .25 click 1
    sleep .7
    xdotool key --delay 300 ctrl+z ctrl+y ctrl+s
    sleep 1
    "$binary" --inspect "$scratch/book.xlsx" > "$scratch/book.json"
    python3 - "$scratch/book.json" "$2" <<'PY'
import json,sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
result = cells["B512"]
mode = sys.argv[2]
expected = {"fragmented-average":"11", "fragmented-min":"10", "fragmented-max":"-10"}[mode]
assert result["value"] == expected, result
if mode == "fragmented-average":
    refs = ",".join(f"B{i}" for i in range(1,511,2))
    assert result["input"] == f"=(SUM({refs})+SUM(B511))/(COUNT({refs})+COUNT(B511))", result
else:
    assert result["input"].startswith("=IF(COUNT("), result
    assert "B511" in result["input"], result
print("256 visible groups:", mode, result["value"])
PY
    if [[ -n ${3:-} ]]; then
        (set -C; cat "$scratch/book.xlsx" > "$3/$2.xlsx")
    fi
    exit 0
fi
if [[ ${2:-} == status-details ]]; then
    # B1:B3 includes a heading, so COUNTA and COUNT must differ.
    xdotool key --delay 190 ctrl+Home Right shift+Down shift+Down
    for width in 1460 960; do
        height=940
        offset=0
        if [[ $width == 960 ]]; then height=600; offset=300; fi
        xdotool windowsize --sync "$window" "$width" "$height"
        sleep .5
        status_click() {
            xdotool mousemove --window "$window" "$(($1 - offset))" "$((height - 11))" click 1
            sleep .25
        }
        check_value() {
            printf pending | xclip -selection clipboard
            status_click "$1"
            actual=$(timeout 3 xclip -selection clipboard -o)
            echo "width=$width $1 expected=$2 got=$actual"
            [[ $actual == "$2" ]]
        }
        check_value 872 3
        status_click 783
        check_value 822 2
        check_value 870 2
        check_value 915 3
        status_click 783
        check_value 828 2.5
        check_value 920 5
        # Whole-yen inputs display a fractional mean. Copy only the raw number.
        xdotool key --delay 190 ctrl+Home Right Down shift+Down ctrl+shift+4
        sleep .5
        check_value 832 2.5
        check_value 925 5
        status_click 770
        check_value 824 2
        check_value 921 3
        status_click 778
        xdotool key --delay 190 ctrl+z ctrl+Home Right shift+Down shift+Down
        sleep .5
    done
    exit 0
fi
if [[ ${2:-} == stable-controls ]]; then
    # Change the optional buttons repeatedly, without moving the click target.
    for width in 1460 960; do
        if [[ $width == 960 ]]; then
            height=600
            y=111
        else
            height=940
            y=167
        fi
        xdotool windowsize --sync "$window" "$width" "$height"
        sleep .6
        for target in names numbers blank pair sum; do
            case "$target" in
                names) keys=(Down shift+Down); expected=2; option=4 ;;
                numbers) keys=(Right Down shift+Down); expected=2.5; option=0 ;;
                blank) keys=(Right Down Down Down); expected=2.5; option=0 ;;
                pair) keys=(Down shift+Down shift+Right); expected=$'2\t2'; option=4 ;;
                sum) keys=(Right Right Down Down Down); expected=1050 ;;
            esac
            xdotool key --delay 140 ctrl+Home "${keys[@]}"
            sleep .35
            if [[ $target == sum ]]; then
                xdotool mousemove --window "$window" "$((width - 40))" "$y" sleep .2 click 1
            else
                xdotool mousemove --window "$window" "$((width - 126))" "$y" sleep .2 click 1
                sleep .35
                xdotool mousemove --window "$window" "$((width - 126))" "$((y + 25 + option * 25))" sleep .2 click 1
            fi
            sleep .6
            printf 'not copied' | xclip -selection clipboard -in
            sleep .15
            xdotool key ctrl+c
            sleep .4
            actual=$(timeout 3 xclip -selection clipboard -o)
            printf 'width=%s %s: %s\n' "$width" "$target" "$actual"
            test "$actual" = "$expected"
            xdotool key ctrl+z
            sleep .45
        done
    done
    exit 0
fi
if [[ ${2:-} == aggregate-units ]]; then
    # Average two whole-yen amounts. The result needs fractional precision.
    xdotool key --delay 190 ctrl+Home Right Down shift+Down ctrl+shift+4
    sleep 0.4
    xdotool key --delay 180 ctrl+Home ctrl+a
    sleep 0.6
    xdotool mousemove --window "$window" "$aggregate_x" 167 click 1
    sleep 0.4
    xdotool mousemove --window "$window" "$aggregate_x" 192
    sleep 0.3
    xdotool click 1
    sleep 0.7
    xdotool key ctrl+s
    sleep 1
    "$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
    python3 - "$scratch/book.json" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
for key in ['B2', 'B3', 'B4']:
    cell = cells[key]
    print(key, cell['input'], cell['value'], cell['display'])
assert cells['B4']['input'] == '=AVERAGE(B2:B3)'
assert cells['B4']['value'] == '2.5'
assert cells['B4']['display'] == '¥2.50'
assert [cells[k]['display'] for k in ('B2', 'B3')] == ['¥2', '¥3']
PY
    exit 0
fi
if [[ ${2:-} == counta || ${2:-} == counta-* ]]; then
    if [[ $2 == counta-below ]]; then
        xdotool key --delay 180 ctrl+Home Down Down Down Down
    elif [[ $2 == counta-cleared || $2 == counta-table ]]; then
        xdotool key --delay 180 ctrl+Home shift+Down shift+Down shift+Down
    elif [[ $2 == counta-filter ]]; then
        xdotool key --delay 180 ctrl+Home shift+Down shift+Down
    else
        xdotool key --delay 180 ctrl+Home Down shift+Down
    fi
    sleep .4
    xdotool mousemove --window "$window" "$aggregate_x" 167 click 1
    sleep .4
    xdotool mousemove --window "$window" "$aggregate_x" 292 sleep .25 click 1
    sleep .7
    xdotool key --delay 300 ctrl+z ctrl+y
    sleep .6
    if [[ $2 == counta-* ]]; then
        source scripts/linux-save-check.sh
        save_changed_workbook "$book"
    else
        xdotool key ctrl+s
        book="$scratch/book.xlsx"
        sleep 1
    fi
    "$binary" --inspect "$book" | python3 -c '
import json, sys
s = json.load(sys.stdin)["content"]["Sheets"][0]["cells"]
target, expected, count = {
    "counta": ("A4", "=COUNTA(A2:A3)", "2"),
    "counta-filter": ("A5", "=SUBTOTAL(103,A2:A4)", "2"),
    "counta-cleared": ("A5", "=COUNTA(A2:A4)", "3"),
    "counta-below": ("A5", "=COUNTA(A2:A4)", "3"),
    "counta-table": ("A5", "=COUNTA(A2:A4)", "2"),
}[sys.argv[1]]
print(target, s[target]["input"], s[target]["value"])
assert s[target]["input"] == expected and s[target]["value"] == count
if sys.argv[1] == "counta-table":
    assert not s.get("A4", {}).get("input") and s["E3"]["input"] == "999"
' "$2"
    "$binary" --export-print "$book" "$scratch/output.pdf"
    python3 -B - "$scratch/output.pdf" "$2" <<'PY'
from pathlib import Path
import runpy, sys
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[1]))
assert len(pages) == 1
text = "".join(op for op in pages[0] if isinstance(op, str))
print("Printed totals", text)
if sys.argv[2] == "counta-filter":
    assert "中文 / 한국어5800400021012600" in text and "Tiếng Việt" not in text
elif sys.argv[2] in ("counta-cleared", "counta-below"):
    assert "Tiếng Việt22500500031012600" in text
elif sys.argv[2] == "counta-table":
    assert "Tiếng Việt" not in text and "22500500021012600" in text
else:
    assert text.endswith("鉛筆2300手帳37502")
PY
    exit 0
fi
if [[ ${2:-} == aggregates ]]; then
    for option in 0 1 2 3; do
        xdotool key --delay 180 ctrl+Home ctrl+a
        sleep 0.4
        xdotool mousemove --window "$window" "$aggregate_x" 167 click 1
        sleep 0.4
        xdotool mousemove --window "$window" "$aggregate_x" "$((192 + option * 25))"
        sleep 0.25
        xdotool click 1
        sleep 0.7
        xdotool key ctrl+c
        sleep 0.45
        actual=$(timeout 3 xclip -selection clipboard -o)
        printf 'Aggregate %s: %s\n' "$option" "$actual"
        case $option in
            0) test "$actual" = $'2.5\t525' ;;
            1) test "$actual" = $'2\t2' ;;
            2) test "$actual" = $'3\t750' ;;
            3) test "$actual" = $'2\t300' ;;
        esac
        if [[ $option != 3 ]]; then
            xdotool key ctrl+z
            sleep 0.5
        fi
    done
    xdotool key ctrl+s
    sleep 1
    "$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
    grep -Fq '"input": "=MIN(B2:B3)"' "$scratch/book.json"
    grep -Fq '"input": "=MIN(C2:C3)"' "$scratch/book.json"
    exit 0
fi
if [[ ${2:-} == subtotals ]]; then
    # Add a subtotal row and ask for both the row and column totals.
    xdotool key --delay 150 ctrl+Home Down Down Down
    printf '小計\t=ROUND(SUBTOTAL(9,B2:B3),0)\t=SUBTOTAL(9,C2:C3)' | xclip -selection clipboard
    sleep 0.4
    xdotool key ctrl+v
    sleep 0.7
    xdotool key --delay 150 ctrl+Home Right Down shift+Right shift+Right shift+Down shift+Down shift+Down alt+equal
    sleep 0.8
    xdotool key ctrl+c
    sleep 0.5
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf 'Totals with subtotals: %s\n' "$actual"
    test "$actual" = $'2\t300\t302\n3\t750\t753\n5\t1050\t1055\n5\t1050\t1055'
    xdotool key ctrl+s
    sleep 1
    "$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
    python3 - "$scratch/book.json" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
for key, area, expected in [('B5','B2:B4','5'), ('C5','C2:C4','1050'), ('D5','B2:C4','1055')]:
    assert cells[key]['input'] == f'=SUBTOTAL(9,{area})', cells[key]['input']
    assert cells[key]['value'] == expected, cells[key]['value']
PY
    exit 0
fi
if [[ ${2:-} == saved-filter || ${2:-} == filtered-tail ]]; then
    source scripts/linux-save-check.sh
    # Select just the two visible prices. C5 must receive the total in both cases.
    xdotool key --delay 180 ctrl+Home Right Right Down shift+Down
    sleep 0.5
    xdotool key ctrl+c
    sleep 0.4
    prices=$(timeout 3 xclip -selection clipboard -o)
    printf 'Copied prices: %s\n' "$prices"
    if [[ $2 == saved-filter ]]; then
        test "$prices" = $'1200\n2500'
    else
        test "$prices" = $'1200\n800'
    fi
    xdotool key --delay 150 alt+equal
    sleep 0.5
    save_changed_workbook "$book"
    python3 -B scripts/saved_filter_fixture.py verify "$book" "$2"
    exit 0
fi
xdotool key --delay 150 ctrl+a alt+equal
sleep 0.6
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf 'AutoSum: %s\n' "$actual"
test "$actual" = $'5\t1050'
xdotool key ctrl+z
sleep 0.5
# Select B2:D4 including both empty edges.
xdotool mousemove --window "$window" 165 252 click 1
sleep 0.4
xdotool key --delay 150 shift+Right shift+Right shift+Down shift+Down alt+equal
sleep 0.6
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf 'Two-way totals: %s\n' "$actual"
test "$actual" = $'2\t300\t302\n3\t750\t753\n5\t1050\t1055'
xdotool key ctrl+z
sleep 0.5
xdotool mousemove --window "$window" 85 225 click 1
sleep 0.4
xdotool key ctrl+a
sleep 0.4
xdotool mousemove --window "$window" "$sum_x" 167
sleep 0.2
xdotool click 1
sleep 0.6
xdotool key ctrl+s
sleep 1
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
grep -Fq '"input": "=SUM(B2:B3)"' "$scratch/book.json"
grep -Fq '"input": "=SUM(C2:C3)"' "$scratch/book.json"
echo 'Both formulas survived XLSX save and reopen.'
cell() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click 1
    sleep 0.35
}
sum_and_check() {
    xdotool key --delay 150 alt+equal
    sleep 0.45
    xdotool key ctrl+c
    sleep 0.4
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Expected $1, copied $result"
    test "$result" = "$1"
}
# A blank D2 has numbers only to its left. D3 then has a number above it.
cell 340 252
sum_and_check 302
cell 340 280
sum_and_check 302
xdotool key ctrl+z
sleep 0.5
cell 165 280
xdotool key shift+Right
sleep 0.3
sum_and_check 753
# A second attempt must leave B3:C3 selected and D3 intact.
cell 165 280
xdotool key shift+Right
sleep 0.3
sum_and_check $'3\t750'
ISOLATED
