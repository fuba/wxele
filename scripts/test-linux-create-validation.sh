#!/usr/bin/env bash
# Use a private X server for the pointer and keyboard, including the popup.
set -euo pipefail
unset DISPLAY WAYLAND_DISPLAY
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$1" "${2:-row}" <<'ISOLATED'
set -euo pipefail
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
binary=$1
case $2 in
    row) select_axis=shift+space; moved=G32 ;;
    column) select_axis=ctrl+space; moved=H31 ;;
    reference|master|legacy-master) ;;
    *) exit 2 ;;
esac
stop_app() {
    if [[ -n ${app:-} ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop_app; rm -rf -- "$scratch"' EXIT
open_book() {
    "$binary" --open "$book" --ribbon データ &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app" | head -1)
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1.5
    xdotool mousemove 53 156 click 1 sleep .2 key ctrl+a
    xdotool type --delay 80 "$1"
    xdotool key Return sleep .6
}
choose_and_save() {
    xdotool mousemove 1270 158 click 1 sleep .4 mousemove 1230 "$1" click 1 sleep .6
    save_changed_workbook "$book"
    stop_app
    "$binary" --portable-fonts --inspect "$book" > "$scratch/report.json"
    python3 -B - "$scratch/report.json" "$2" "$3" <<'PY'
import json,sys
sheets = json.load(open(sys.argv[1]))['content']['Sheets']
assert any(s['cells'].get(sys.argv[2], {}).get('value') == sys.argv[3] for s in sheets), sys.argv
PY
}
if [[ $2 == legacy-master ]]; then
    book="$scratch/master.xls"
    cp examples/見積書.xls "$book"
    "$binary" --open "$book" --ribbon 挿入 &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app" | head -1)
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 840
    sleep 1.8
    xdotool mousemove 200 65 click 1 sleep 1 key ctrl+Page_Up sleep .7
    save_changed_workbook "$book"
    stop_app
    open_book G32:G34
    xdotool mousemove 1157 55 click 1 sleep .55
    printf "%s" "='見積書 (2)'!B14:B15" | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
    sleep .3
    xdotool mousemove 306 68 click 1 sleep .25 key ctrl+v sleep .6
    xdotool mousemove 574 56 click 1 sleep .5
    choose_and_save 208 G32 印刷・製本
    open_book G34
    choose_and_save 182 G34 デザイン制作
    echo 'Verified BIFF dropdown after reopening the duplicated estimate'
    exit 0
fi
if [[ $2 == master ]]; then
    book="$scratch/master.xlsx"
    cp examples/売上月報.xlsx "$book"
    open_book G32:G34
    xdotool mousemove 1277 55 click 1 sleep .55
    printf '=月報!A2:A4' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
    sleep .3
    xdotool mousemove 306 68 click 1 sleep .25 key ctrl+v sleep .6
    xdotool mousemove 574 56 click 1 sleep .5
    choose_and_save 208 G32 中旬
    open_book G34
    choose_and_save 182 G34 上旬
    python3 -B - "$book" <<'CHECK'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as archive:
    book = ET.fromstring(archive.read('xl/workbook.xml'))
    names = {n.get('name'): n.text for n in book.findall('.//{*}definedName')}
    sheet = ET.fromstring(archive.read('xl/worksheets/wxele-sheet1.xml'))
    rule, = sheet.findall('.//{*}dataValidation')
    assert names[rule.findtext('{*}formula1')] == "'月報'!$A$2:$A$4", names
    assert rule.get('sqref') == 'G32:G34'
CHECK
    open_book G32
    xdotool key --delay 250 ctrl+x Down Down Down Down ctrl+v
    sleep .8
    save_changed_workbook "$book"
    stop_app
    open_book G36
    choose_and_save 182 G36 上旬
    echo 'Verified cross-sheet dropdown, workbook name and cut after reopening'
    exit 0
fi
for ext in xlsx xls; do
    book="$scratch/check.$ext"
    if [[ $ext == xlsx ]]; then
        cp examples/売上集計.xlsx "$book"
        button=1276
    else
        cp examples/見積書.xls "$book"
        button=1157
    fi
    if [[ $2 == reference ]]; then
        open_book J30
        printf 'Tokyo\nOsaka' | xclip -selection clipboard -silent 2>"$scratch/clipboard.log"
        sleep .3
        xdotool key ctrl+v sleep .8
        save_changed_workbook "$book"
        stop_app
        open_book G30:G31
        xdotool mousemove "$button" 55 click 1 sleep .55
        xdotool mousemove 306 68 click 1 sleep .25 type --delay 75 '=$J$30:$J$31'
        xdotool mousemove 574 56 click 1 sleep .5
        choose_and_save 208 G30 Osaka
        open_book J30:J31
        xdotool key --delay 250 ctrl+x Right Right ctrl+v
        sleep .8
        save_changed_workbook "$book"
        stop_app
        open_book G30
        xdotool key --delay 250 ctrl+x Down Down Down ctrl+v
        sleep .8
        save_changed_workbook "$book"
        stop_app
        open_book G33
        choose_and_save 182 G33 Tokyo
        open_book G31
        choose_and_save 208 G31 Osaka
        python3 -B - "$scratch/report.json" <<'CHECK'
import json, sys
cells = json.load(open(sys.argv[1]))['content']['Sheets'][0]['cells']
values = {k: cells.get(k, {}).get('value') or '' for k in
          ('G30', 'G31', 'G33', 'J30', 'J31', 'L30', 'L31')}
assert values == {'G30': '', 'G31': 'Osaka', 'G33': 'Tokyo', 'J30': '', 'J31': '',
                  'L30': 'Tokyo', 'L31': 'Osaka'}, values
CHECK
        echo "$ext moved candidate range and dropdown independently"
        continue
    fi
    open_book G30:G31
    xdotool mousemove "$button" 55 click 1 sleep .55
    xdotool mousemove 306 68 click 1 sleep .25 type --delay 75 'Tokyo,Osaka'
    xdotool mousemove 574 56 click 1 sleep .5
    choose_and_save 208 G30 Osaka
    # Clear only the anchor and make sure the other row keeps its dropdown.
    open_book G30
    xdotool mousemove "$button" 55 click 1 sleep .55
    xdotool mousemove 626 56 click 1 sleep .5
    save_changed_workbook "$book"
    stop_app
    if [[ $ext == xlsx ]]; then
        python3 -B - "$book" <<'CHECK'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as archive:
    refs = [rule.get("sqref") for name in archive.namelist()
            if name.startswith("xl/worksheets/") and name.endswith(".xml")
            for rule in ET.fromstring(archive.read(name)).findall(".//{*}dataValidation")
            if rule.findtext("{*}formula1") == '"Tokyo,Osaka"']
    assert refs in (["G31:G31"], ["G31"]), refs
CHECK
    fi
    open_book G31
    choose_and_save 182 G31 Tokyo
    # The rule and its value must move together when a row or column is added.
    open_book G31
    xdotool key --delay 320 "$select_axis" ctrl+shift+equal
    sleep .8
    save_changed_workbook "$book"
    stop_app
    open_book "$moved"
    choose_and_save 208 "$moved" Osaka
    open_book G31
    xdotool key --delay 320 "$select_axis" ctrl+minus
    sleep .8
    save_changed_workbook "$book"
    stop_app
    open_book G31
    choose_and_save 182 G31 Tokyo
    # Paste to a fresh row, save and choose from the copied dropdown after reopening.
    open_book G31
    xdotool key --delay 250 ctrl+c Down Down Down Down ctrl+v
    sleep .8
    save_changed_workbook "$book"
    stop_app
    open_book G35
    choose_and_save 208 G35 Osaka
    # A cut must transfer the dropdown, not just its displayed value.
    open_book G35
    xdotool key --delay 250 ctrl+x Down Down ctrl+v
    sleep .8
    save_changed_workbook "$book"
    stop_app
    open_book G37
    choose_and_save 182 G37 Tokyo
    echo "$ext list created, partially cleared, copied, moved and reused after $2 insertion and deletion"
done
ISOLATED
