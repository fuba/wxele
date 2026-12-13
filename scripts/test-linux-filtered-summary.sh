#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
width=${2:-1280}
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
    xdotool windowsize --sync "$window" "$width" 720
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
printf '商品,地域,金額\n鉛筆,東京,100\n鉛筆,大阪,900\n手帳,東京,200\n手帳,東京,50\n手帳,大阪,400\n' >"$scratch/input.csv"
launch "$scratch/input.csv" --ribbon データ
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.5
}
check_copy() {
    keys ctrl+c
    actual=$(timeout 3 xclip -selection clipboard -o)
    printf '%s\n' "$actual"
    test "$actual" = "$1"
}
click 402 51
printf '@B=東京' | xclip -selection clipboard -silent 2>"$scratch/paste.log"
keys ctrl+v
click 492 60
keys ctrl+Home shift+Down shift+Down shift+Right shift+Right
check_copy $'鉛筆\t東京\t100\n手帳\t東京\t200\n手帳\t東京\t50'
keys ctrl+Home
click 999 61
export MODE=${2:-basic}
if [[ $MODE == details ]]; then click 102 75; fi
click 255 61
keys ctrl+Home shift+Down shift+Down shift+Right
check_copy $'項目\t合計\n手帳\t250\n鉛筆\t100'
keys ctrl+Page_Up ctrl+Home shift+Down shift+Down shift+Right shift+Right
check_copy $'鉛筆\t東京\t100\n手帳\t東京\t200\n手帳\t東京\t50'
keys ctrl+Home
click 145 99
click 230 105
click 255 61
keys ctrl+s
for attempt in {1..60}; do
    [[ -s $scratch/book.xlsx ]] && break
    sleep 0.15
done
"$binary" --inspect "$scratch/book.xlsx" >"$scratch/book.json"
python3 - "$scratch/book.json" <<'PY'
import json, sys, os
sheets = json.load(open(sys.argv[1]))["content"]["Sheets"]
assert len(sheets) == 3, [s["name"] for s in sheets]
for sheet, expected in zip(sheets[1:], [{"手帳":"250", "鉛筆":"100"}, {"手帳":"650", "鉛筆":"1000"}]):
    cells = sheet["cells"]
    totals = {cells[f"A{r}"]["display"]:cells[f"B{r}"]["value"] for r in [2, 3]}
    print(sheet["name"], totals)
    assert totals == expected
    if os.environ["MODE"] == "details":
        assert cells["A4"]["display"] == "総合計"
        expected_stats = [350, 3, 350/3, 50, 200] if totals["手帳"] == "250" else [1650, 5, 330, 50, 900]
        for col, number in zip("BCDEF", expected_stats):
            assert abs(float(cells[col+"4"]["value"]) - number) < 1e-9, cells[col+"4"]
        assert cells["F1"]["display"] == "最大"
        assert cells["A1"]["style"]["bold"]
        if totals["手帳"] == "250":
            assert cells["D4"]["display"] == "116.67", cells["D4"]
        else:
            assert cells["B4"]["display"] == "1,650", cells["B4"]
        print("Saved statistics verified", expected_stats)
PY
ISOLATED
