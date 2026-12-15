#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
export BOOK_EXT=${2:-xlsx}
zoom_find=false
if [[ $BOOK_EXT == address-zoom || $BOOK_EXT == find-zoom ]]; then
    zoom_find=true
    BOOK_EXT=${BOOK_EXT%-zoom}
fi
[[ $BOOK_EXT == xls || $BOOK_EXT == xlsx || $BOOK_EXT == workbook || $BOOK_EXT == current || $BOOK_EXT == find || $BOOK_EXT == address ]] || exit 2
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.$BOOK_EXT"; exit 0 ;;
        --filename=*.pdf) echo "$TABLE_TEST_OUTPUT/preview.pdf"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
launch() {
    "$binary" --open "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
if [[ $BOOK_EXT == current || $BOOK_EXT == find || $BOOK_EXT == address ]]; then
    launch "${3:-examples/売上月報.xlsx}" --preview
    click_preview() {
        xdotool mousemove --window "$window" "$1" 23 click 1
        sleep 0.7
    }
    export_preview() {
        click_preview 104
        for _ in {1..80}; do
            if [[ -s $scratch/preview.pdf ]] && tail -c 32 "$scratch/preview.pdf" | grep -q '%%EOF'; then
                mv "$scratch/preview.pdf" "$scratch/$1.pdf"
                return
            fi
            sleep 0.1
        done
        echo "No complete PDF for $1" >&2
        return 1
    }
    if [[ $BOOK_EXT == find || $BOOK_EXT == address ]]; then
        if $zoom_find; then
            xdotool mousemove --window "$window" 690 420 keydown ctrl
            xdotool click --repeat 5 --delay 450 4
            xdotool keyup ctrl
            sleep .7
        fi
        keys ctrl+f
        if [[ $BOOK_EXT == find ]] && ! $zoom_find; then
            # Nine April dates match on page one. Track the active outline,
            # not just the unchanged set of yellow search results.
            active_row() {
                python3 - "$window" <<'ROW'
import ctypes as c, sys
x = c.CDLL("libX11.so.6")
x.XOpenDisplay.restype = x.XGetImage.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
image = c.c_void_p(x.XGetImage(display, int(sys.argv[1]), 180, 150, 1100, 740, -1, 2))
assert image.value
def outline(pixel):
    r, g, b = pixel >> 16 & 255, pixel >> 8 & 255, pixel & 255
    return abs(r - 173) < 5 and abs(g - 72) < 5 and b < 5
rows = [j for j in range(740) for i in range(0, 1100, 2) if outline(x.XGetPixel(image, i, j))]
assert len(rows) >= 10, "No active search outline"
print(sum(rows) // len(rows))
ROW
            }
            xdotool type --delay 75 '2026/04/0'
            keys Return
            first=$(active_row)
            keys F3
            second=$(active_row)
            keys shift+F3
            back=$(active_row)
            echo "Active match rows $first -> $second -> $back"
            (( second > first && back == first ))
            keys ctrl+f ctrl+a
        fi
        if [[ $BOOK_EXT == address ]]; then
            xdotool mousemove --window "$window" 238 118 sleep .2 click 1
            sleep .3
            xdotool type --delay 75 'A31:D31'
        else
            # The displayed date on the last row is stored as a numeric serial.
            xdotool type --delay 75 '2026/04/30'
        fi
        keys Return
        sleep 0.5
        count_marks() {
            python3 - "$window" <<'PY'
import ctypes as c, sys
x = c.CDLL('libX11.so.6')
x.XOpenDisplay.restype = x.XGetImage.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
image = c.c_void_p(x.XGetImage(display, int(sys.argv[1]), 180, 160, 1100, 740, -1, 2))
assert image.value
def amber(pixel):
    r, g, b = pixel >> 16 & 255, pixel >> 8 & 255, pixel & 255
    return r >= 245 and 205 <= g <= 230 and 110 <= b <= 135
print(sum(amber(x.XGetPixel(image, i, j)) for j in range(740) for i in range(1100)))
PY
        }
        marked=$(count_marks)
        if $zoom_find; then
            # Rebuilding the keyed scrollable for another magnification must
            # also keep the result on screen.
            xdotool mousemove --window "$window" 690 420 keydown ctrl sleep .2 click 5 keyup ctrl
            sleep .8
            resized=$(count_marks)
            echo "Highlight pixels before and after zoom change $marked $resized"
            (( marked > 50 && resized > 50 && marked != resized ))
        fi
        # Select by query without relying on the current page command.
        xdotool mousemove --window "$window" 470 118 sleep .2 click 1
        sleep .7
        xdotool getwindowname "$window" | grep -E '印刷プレビュー 2/[0-9]+（印刷対象 1ページ） — Wxele$'
        export_preview matches
        click_preview 410 # Clear
        export_preview restored
        keys Escape
        sleep 0.5
        cleared=$(count_marks)
        echo "Highlight pixels with search open $marked and closed $cleared"
        (( marked > cleared + 50 ))
    else
        xdotool mousemove --window "$window" 687 420 click 5
    fi
    sleep 0.8
    xdotool getwindowname "$window" | grep -E '印刷プレビュー 2/[0-9]+ — Wxele$'
    click_preview 410 # Current page only
    xdotool getwindowname "$window" | grep -E '印刷プレビュー 2/[0-9]+（印刷対象 1ページ） — Wxele$'
    if [[ $BOOK_EXT != find && $BOOK_EXT != address && -z ${3:-} ]]; then
        # Change horizontal centering without losing the single-page selection.
        xdotool mousemove --window "$window" 442 79 sleep 0.3 click 1
        sleep 0.8
    fi
    export_preview current
    click_preview 410 # Clear
    xdotool getwindowname "$window" | grep -E '印刷プレビュー [0-9]+/[0-9]+ — Wxele$'
    export_preview all
    choose_pages() {
        xdotool mousemove --window "$window" 333 44 sleep .2 click 1
        sleep .3
        xdotool mousemove --window "$window" 333 "$1" sleep .2 click 1
        sleep .7
    }
    if [[ $BOOK_EXT == find || $BOOK_EXT == address ]]; then
        # Export the complement without first navigating to a match.
        sleep .7
        keys ctrl+f
        if [[ $BOOK_EXT == address ]]; then
            xdotool mousemove --window "$window" 238 80 sleep .2 click 1
            sleep .3
            xdotool type --delay 75 'A31:D31'
        else
            xdotool type --delay 75 '2026/04/30'
        fi
        sleep .4
        xdotool mousemove --window "$window" 563 80 sleep .2 click 1
        sleep .7
        xdotool getwindowname "$window" | grep -E '印刷プレビュー 1/[0-9]+（印刷対象 1ページ） — Wxele$'
        export_preview excluded
        python3 -B - "$scratch" <<'CHECK'
import runpy, sys
from pathlib import Path
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
folder = Path(sys.argv[1])
all_pages = pages(folder / "all.pdf")
assert len(all_pages) == 2 and all_pages[0] != all_pages[1]
assert pages(folder / "excluded.pdf") == [all_pages[0]], "excluded page leaked into PDF"
assert pages(folder / "matches.pdf") == [all_pages[1]], "wrong search selection"
assert pages(folder / "restored.pdf") == all_pages, "clearing matches did not restore all pages"
assert pages(folder / "current.pdf") == [all_pages[1]], "preview search failed to navigate to page 2"
print("Found the requested content on page 2 and exported the matching page.")
CHECK
        exit 0
    fi
    choose_pages 86 # Odd
    export_preview odd
    choose_pages 107 # Even
    export_preview even
    choose_pages 65 # Both
    choose_pages 128 # Reverse
    export_preview reverse
    # The first page in the reversed preview still has original number 2.
    choose_pages 170 # From the displayed page to the end
    export_preview from
    choose_pages 191 # From the beginning through the displayed page
    export_preview through
    choose_pages 149 # Omit the second page
    export_preview omit
    choose_pages 149 # Refuse to remove the last remaining page
    export_preview final
    python3 -B - "$scratch" <<'CHECK'
import re, runpy, sys
from pathlib import Path
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
folder = Path(sys.argv[1])
all_pages = pages(folder / "all.pdf")
current = folder / "current.pdf"
assert len(all_pages) == 2 and all_pages[0] != all_pages[1], len(all_pages)
assert pages(current) == [all_pages[1]], "current page was not the second page"
assert pages(folder / "odd.pdf") == all_pages[:1]
assert pages(folder / "even.pdf") == all_pages[1:]
assert pages(folder / "reverse.pdf") == all_pages[::-1]
assert pages(folder / "from.pdf") == all_pages[1:], "from displayed page"
assert pages(folder / "through.pdf") == all_pages, "through displayed page"
assert pages(folder / "omit.pdf") == all_pages[:1], "omit displayed page"
assert pages(folder / "final.pdf") == all_pages[:1], "must not revert to all pages"
assert re.findall(rb"/St (\d+)\b", current.read_bytes()) == [b"2"]
print("Verified current, all, odd, even, reverse, from, through and omitted PDF pages.")
CHECK
    exit 0
fi
if [[ $BOOK_EXT == workbook ]]; then
    # Start on 明細, navigate to 月報 via the workbook preview.
    book="$scratch/monthly.xlsx"
cp examples/売上月報.xlsx "$book"
launch "$book"
keys ctrl+p
sleep 1
xdotool mousemove --window "$window" 889 29 click 1
sleep 0.6
xdotool mousemove --window "$window" 934 86 click 1
sleep 1
xdotool mousemove --window "$window" 687 420 click 5 sleep 0.7 click 5
sleep 1
xdotool mousemove --window "$window" 490 190
sleep 0.3
xdotool click --repeat 2 --delay 140 1
sleep 0.8
keys ctrl+c
actual=$(timeout 4 xclip -selection clipboard -o)
echo "Workbook page 3 cell: $actual"
test "$actual" = "中旬"
xdotool type --delay 80 Middle
keys Return
save_changed_workbook "$book"
# Reopening print preview after saving should return to the edited cell's
# page, even after Enter moved the active selection down by one row.
keys ctrl+p
sleep 1
xdotool mousemove --window "$window" 490 190
sleep 0.3
xdotool click --repeat 2 --delay 140 1
sleep 0.8
keys ctrl+c
actual=$(timeout 4 xclip -selection clipboard -o)
echo "Preview after saving: $actual"
test "$actual" = Middle
"$binary" --inspect "$book" > "$scratch/result.json"
python3 - "$scratch/result.json" <<'PY'
import json, sys
sheets=json.load(open(sys.argv[1],encoding="utf8"))["content"]["Sheets"]
assert sheets[1]["cells"]["A3"]["display"] == "Middle"
assert sheets[0]["cells"]["A3"]["display"] == "2026/04/02"
PY
    exit 0
fi
printf '商品,数量,社内用\n鉛筆,12,PRIVATE\n手帳,24,OMIT\n' >"$scratch/source.csv"
launch "$scratch/source.csv" --ribbon "ページ レイアウト"
keys ctrl+p
sleep 0.8
# Test B2 at page fit and again after zooming and scrolling the page.
if [[ $BOOK_EXT == xls ]]; then
    xdotool mousemove --window "$window" 690 420
    xdotool keydown ctrl click 4 sleep 0.6 click 4 keyup ctrl
    sleep 1
    xdotool click 5
    sleep 0.7
    xdotool mousemove --window "$window" 535 133
else
    xdotool mousemove --window "$window" 544 166
fi
# A single click must leave print preview open.
sleep 0.3
xdotool click 1
sleep 1
xdotool click --repeat 2 --delay 140 1
sleep 0.8
keys ctrl+c
test "$(timeout 4 xclip -selection clipboard -o)" = 12
xdotool type --delay 80 37
keys Return
book="$scratch/book.$BOOK_EXT"
save_changed_workbook "$book"
"$binary" --inspect "$book" > "$scratch/result.json"
python3 - "$scratch/result.json" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1], encoding="utf8"))["content"]["Sheets"][0]["cells"]
assert cells["B2"]["display"] == "37", cells["B2"]
assert cells["A1"]["display"] == "商品"
assert cells["B3"]["display"] == "24"
print("Preview double-click returned to B2 and saved the edit.")
PY
ISOLATED
