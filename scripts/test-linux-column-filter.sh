#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
# This scenario exercises the full two-row toolbar and its cell coordinates.
mkdir -p "$XDG_STATE_HOME/wxele"
printf false > "$XDG_STATE_HOME/wxele/sheet-home-single-row"
if [[ ${2:-} == workbook || ${2:-} == save-* ]]; then
    source scripts/linux-save-check.sh
    book="$scratch/sales.xlsx"
    python3 -B - "$book" "${2:-}" <<'PY'
from pathlib import Path
import sys, zipfile
source = Path('examples/売上集計.xlsx')
if sys.argv[2] == 'save-table':
    from scripts import table_sales_fixture
    source = Path(sys.argv[1]).with_name('table.xlsx')
    table_sales_fixture.create(source, 'append')
with zipfile.ZipFile(source) as src, zipfile.ZipFile(sys.argv[1], "w") as dst:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/worksheets/wxele-sheet1.xml":
            if sys.argv[2].startswith('save-'):
                data = data.replace(b'SUM(D2:D4)', b'SUBTOTAL(9,D2:D4)')
            if sys.argv[2] == 'save-table':
                data = data.replace(b'</sheetData>', b'</sheetData><sheetProtection sheet="1" autoFilter="0"/>')
            for label, region in [("日本語 🦀","東京"), ("中文 / 한국어","大阪"), ("Tiếng Việt","東京")]:
                data = data.replace(label.encode(), region.encode())
        dst.writestr(name, data)
PY
else
    printf '地域,金額\n大阪,500\n東京,1000\n大阪,900\n東京,3000\n大阪,500\n' >"$scratch/input.csv"
    # Automate the output path only; all filtering and file writes use Wxele.
    export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
    cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.tsv) echo "$TABLE_TEST_OUTPUT/table.tsv"; exit 0 ;;
        --filename=*.csv) echo "$TABLE_TEST_OUTPUT/table.csv"; exit 0 ;;
    esac
done
exit 1
PICKER
    chmod +x "$scratch/zenity"
    book="$scratch/input.csv"
fi
tab=ホーム
if [[ ${2:-} == sort ]]; then
    tab=データ
    printf '地域,金額\n大阪,500\n東京,3000\n大阪,900\n東京,1000\n大阪,500\n' >"$book"
fi
"$1" --open "$book" --ribbon "$tab" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1280 850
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
check() {
    click "$1" 225
    xdotool key ctrl+c
    sleep 0.35
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Expected $2, copied $result"
    test "$result" = "$2"
}
if [[ ${2:-} == keyboard ]]; then
    # The last distinct region is 東京. Verify both visible records and
    # clear the filter via the first enabled menu entry.
    xdotool key --delay 220 ctrl+Home alt+Down End Return
    sleep 0.5
    xdotool key --delay 180 ctrl+Home Right shift+Down ctrl+c
    sleep 0.4
    result=$(timeout 3 xclip -selection clipboard -o)
    printf 'Filtered amounts: %s\n' "$result"
    test "$result" = $'1000\n3000'
    xdotool key --delay 220 ctrl+Home alt+Down Home Return
    sleep 0.5
    xdotool key --delay 180 ctrl+Home ctrl+c
    sleep 0.4
    test "$(timeout 3 xclip -selection clipboard -o)" = 地域
    exit 0
fi
if [[ ${2:-} == save-* ]]; then
    # The table total label 販売実績 sorts after 東京, while 合計 sorts before it.
    if [[ $2 == save-table ]]; then choose 85 7; else choose 85 8; fi
    check 85 東京
    xdotool key --delay 180 ctrl+shift+l
    sleep .6
    save_changed_workbook "$book"
    "$1" --export-print "$book" "$scratch/filtered.pdf"
    python3 -B - "$book" "$2" "$scratch/filtered.pdf" <<'PY'
import runpy, sys, zipfile, xml.etree.ElementTree as ET
from pathlib import Path
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read('xl/worksheets/wxele-sheet1.xml'))
    host = sheet
    if sys.argv[2] == 'save-table':
        assert sheet.find('{*}sheetProtection').get('autoFilter') == '0'
        assert sheet.find('{*}autoFilter') is None
        host = ET.fromstring(book.read('xl/tables/table1.xml'))
    auto = host.find('{*}autoFilter')
    assert auto.get('ref') == 'A1:D4'
    assert auto.find('{*}filterColumn').get('colId') == '0'
    assert auto.find('.//{*}filter').get('val') == '東京'
    assert [r.get('r') for r in sheet.findall('.//{*}row') if r.get('hidden') in ('1','true')] == ['3']
    assert sheet.find(".//{*}c[@r='D5']").findtext('{*}v') == '8600'
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[3]))
printed = "".join(op for page in pages for op in page if isinstance(op,str))
assert "東京" in printed and "大阪" not in printed, printed
print(sys.argv[2], printed)
PY
    exit 0
fi
if [[ ${2:-} == workbook ]]; then
    choose 85 8
    check 85 東京
    click 290 225
    xdotool key --delay 140 shift+Down ctrl+d
    sleep .5
    xdotool key --delay 180 ctrl+b
    sleep .5
    # Fill E from D across the same gaps. Only the visible formulas may move.
    click 495 225
    xdotool key --delay 140 shift+Down shift+Right ctrl+r
    sleep .5
    save_changed_workbook "$book"
    python3 - "$book" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as src:
    root = ET.fromstring(src.read("xl/worksheets/wxele-sheet1.xml"))
    styles = ET.fromstring(src.read("xl/styles.xml"))
fonts = styles.find("{*}fonts")
formats = styles.find("{*}cellXfs")
def bold(address):
    cell = root.find(f".//{{*}}c[@r='{address}']")
    xf = formats[int(cell.get("s", "0"))]
    flag = fonts[int(xf.get("fontId", "0"))].find("{*}b")
    return flag is not None and flag.get("val") not in ("0", "false")
flags = [bold(address) for address in ("B2", "B3", "B4")]
assert flags == [True, False, True], flags
cells = {c.get("r"): c.findtext("{*}v") for c in root.findall(".//{*}c")}
print(cells)
assert [cells[k] for k in ("B2", "B3", "B4", "D2", "D3", "D4", "D5")] == [
    "3", "5", "3", "3600", "4000", "7500", "15100"]
formulas = {c.get("r"): c.findtext("{*}f") for c in root.findall(".//{*}c")}
assert "E3" not in cells and formulas["E2"] == "C2*D2" and formulas["E4"] == "C4*D4", formulas
PY
    exit 0
fi
if [[ ${2:-} == sort ]]; then
    choose 85 7
    check 85 東京
    click 165 225
    xdotool key --delay 130 shift+Down
    sleep .4
    click 152 63
    choose 85 0
    click 165 225
    xdotool key --delay 100 Down shift+Down shift+Down shift+Down shift+Down ctrl+c
    sleep .4
    result=$(timeout 3 xclip -selection clipboard -o)
    printf 'Values after filtered sort: %s\n' "$result"
    test "$result" = $'500\n1000\n900\n3000\n500'
    exit 0
fi
if [[ ${2:-} == fill ]]; then
    for method in single range drag; do
        choose 85 7
        click 165 225
        case "$method" in
            single) xdotool key --delay 130 Down ctrl+d ;;
            range) xdotool key --delay 130 shift+Down ctrl+d ;;
            drag)
                xdotool mousemove --window "$window" 214 240 sleep .2 mousedown 1 sleep .2 \
                    mousemove --window "$window" 214 258 sleep .2 mouseup 1
                ;;
        esac
        sleep .5
        choose 85 0
        click 165 225
        xdotool key --delay 100 Down shift+Down shift+Down shift+Down shift+Down ctrl+c
        sleep .4
        result=$(timeout 3 xclip -selection clipboard -o)
        printf 'Values after filtered %s fill: %s\n' "$method" "$result"
        test "$result" = $'500\n1000\n900\n1000\n500'
        xdotool key ctrl+z
        sleep .5
        click 165 225
        xdotool key --delay 100 Down Down Down Down ctrl+c
        sleep .4
        test "$(timeout 3 xclip -selection clipboard -o)" = 3000
    done
    exit 0
fi
choose 85 7
check 85 東京
# The Osaka record between the two Tokyo rows must not be copied.
xdotool key --delay 100 shift+Down shift+Right ctrl+c
sleep 0.45
result=$(timeout 3 xclip -selection clipboard -o)
printf 'Filtered clipboard: %s\n' "$result"
test "$result" = $'東京\t1000\n東京\t3000'
# Status bar uses only the selected visible rows. Count includes text.
check_summary() {
    click "$1" 841
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Summary expected $2, copied $result"
    test "$result" = "$2"
}
check_summary 690 2000
check_summary 745 4
check_summary 803 4000
choose 165 6
check 165 3000
choose 165 1
check 165 1000
# Add Osaka to the existing Tokyo selection, cancel, then apply.
choose 85 4
click 140 424
xdotool key Escape
sleep 0.3
check 85 東京
choose 85 4
click 140 424
click 140 356
check 85 大阪
choose 165 6
check 165 3000
choose 165 1
check 85 大阪
# Remove Osaka again, preserving Tokyo.
choose 85 4
click 140 424
click 140 356
check 85 東京
click 238 16
click 906 85
click 995 85
printf '\357\273\277東京,1000\r\n東京,3000\r\n' >"$scratch/expected"
cmp "$scratch/expected" "$scratch/table.csv"
printf '\357\273\277東京\t1000\r\n東京\t3000\r\n' >"$scratch/expected"
cmp "$scratch/expected" "$scratch/table.tsv"
echo 'CSV and TSV contain exactly the two visible records.'
click 310 16
# Fill the two Tokyo records with one edit. The hidden Osaka row must survive.
click 165 225
xdotool key shift+Down
sleep 0.4
xdotool type --delay 90 '777'
sleep 0.3
xdotool key ctrl+Return
sleep 0.5
click 165 225
xdotool key --delay 150 shift+Down alt+equal
sleep 0.5
check 85 東京
choose 85 0
check 85 地域
click 165 225
xdotool key --delay 100 Down shift+Down shift+Down shift+Down shift+Down ctrl+c
sleep 0.45
result=$(timeout 3 xclip -selection clipboard -o)
printf 'Amounts after Ctrl+Enter: %s\n' "$result"
test "$result" = $'500\n777\n900\n777\n500'
click 165 225
xdotool key --delay 100 Down Down Down Down Down Down ctrl+c
sleep 0.45
result=$(timeout 3 xclip -selection clipboard -o)
printf 'SUM after clearing Tokyo filter: %s\n' "$result"
test "$result" = 1554
ISOLATED
