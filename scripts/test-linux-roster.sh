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
        --filename=*.tsv) echo "$TABLE_TEST_OUTPUT/table.tsv"; exit 0 ;;
        --filename=*.csv) echo "$TABLE_TEST_OUTPUT/table.csv"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
roster_mode=${2:-basic}
if [[ $roster_mode == multiline ]]; then
    printf '氏名,住所,備考\n青木,"東京都千代田区\n丸の内1丁目","確認済み\n要返信"\n山田,大阪,不要\n' >"$scratch/input.csv"
elif [[ $roster_mode == range ]]; then
    printf '氏名,住所,備考\n青木,東京丸内,確認済み\n山田,大阪,不要\n' >"$scratch/input.csv"
elif [[ $roster_mode == break || $roster_mode == inline ]]; then
    address=東京x丸内
    if [[ $roster_mode == inline ]]; then address=東京丸内; fi
    printf '氏名,住所,備考\n青木,%s,確認済み\n山田,大阪,不要\n' "$address" >"$scratch/input.csv"
elif [[ $roster_mode == paste ]]; then
    printf '氏名,住所,備考\n青木,東京,確認済み\n山田,大阪,不要\n' >"$scratch/input.csv"
elif [[ $roster_mode == kana ]]; then
    printf '氏名,よみ,住所\n小松,こまつ,서울\n鈴木,すゞき,Việt🦀\n高野,ｺｰﾉ,上海\n' >"$scratch/input.csv"
elif [[ $roster_mode == names ]]; then
    printf '氏名,よみ,住所\n山田　花子,やまだ はなこ,서울\n佐藤 一郎,さとう　いちろう,Việt🦀\n青木　優,あおき ゆう,上海\n' >"$scratch/input.csv"
else
    printf "氏名,よみ,住所\n山田,やまだ,서울\n佐藤,さとう,Việt🦀\n青木,あおき,上海\n" >"$scratch/input.csv"
fi
cp "$scratch/input.csv" "$scratch/original"
"$binary" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
height=940
if [[ ${3:-} == single ]]; then height=720; fi
xdotool windowsize --sync "$window" 1460 "$height"
sleep 1
if [[ $roster_mode == paste ]]; then
    xdotool key --delay 120 ctrl+Home Down Right
    printf '"東京\n丸の内"\t"確認済み\n要返信"' | xclip -selection clipboard -i
    xdotool key ctrl+v
    sleep 0.6
    printf '氏名,住所,備考\n青木,"東京\n丸の内","確認済み\n要返信"\n山田,大阪,不要\n' >"$scratch/expected.csv"
fi
if [[ $roster_mode == break || $roster_mode == inline ]]; then
    xdotool key --delay 120 ctrl+Home Down Right
    if [[ $roster_mode == break ]]; then
        xdotool mousemove --window "$window" 267 166 click 1
    else
        xdotool key F2
    fi
    sleep 0.5
    xdotool key --delay 150 End Left Left
    if [[ $roster_mode == break ]]; then xdotool key --delay 150 shift+Left; fi
    xdotool key --delay 150 alt+Return 3 Return
    sleep 0.5
    printf '氏名,住所,備考\n青木,"東京\n3丸内",確認済み\n山田,大阪,不要\n' >"$scratch/expected.csv"
fi
if [[ $roster_mode == range ]]; then
    xdotool key --delay 150 ctrl+Home Down Right shift+Right shift+Down
    xdotool mousemove --window "$window" 267 166 click 1
    sleep 0.5
    xdotool key --delay 150 End Left Left alt+Return ctrl+Return
    sleep 0.5
    printf '氏名,住所,備考\n青木,"東京\n丸内","東京\n丸内"\n山田,"東京\n丸内","東京\n丸内"\n' >"$scratch/expected.csv"
fi
if [[ $roster_mode == multiline || -f $scratch/expected.csv ]]; then
    xdotool key ctrl+s
    for _ in {1..60}; do
        [[ -s "$scratch/book.xlsx" ]] && break
        sleep 0.1
    done
    cmp "$scratch/input.csv" "$scratch/original"
    python3 - "$scratch/book.xlsx" "$roster_mode" <<'CHECK'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read(next(n for n in book.namelist() if n.startswith('xl/worksheets/') and n.endswith('.xml'))))
    heights = {row.get('r'): float(row.get('ht', '0')) for row in sheet.findall('.//{*}row')}
    if sys.argv[2] == "range":
        assert min(heights['2'], heights['3']) > max(24, heights['1']), heights
        styles = ET.fromstring(book.read("xl/styles.xml")).findall("{*}cellXfs/{*}xf")
        for ref in ("B2", "C2", "B3", "C3"):
            cell = sheet.find(f".//{{*}}c[@r='{ref}']")
            style = styles[int(cell.get("s", "0"))]
            assert any(a.get("wrapText") == "1" for a in style.findall("{*}alignment")), ref
    else:
        assert heights['2'] > max(24, heights['1'], heights['3']), heights
CHECK
    expected="$scratch/input.csv"
    if [[ -f $scratch/expected.csv ]]; then expected="$scratch/expected.csv"; fi
    "$binary" --render "$expected" "$scratch/input.png" --print-layout
    "$binary" --render "$scratch/book.xlsx" "$scratch/book.png" --print-layout
    if [[ $roster_mode == paste ]]; then
        # The one-line formula bar must copy real line breaks and edit
        # after the break without replacing it with the display marker.
        xdotool mousemove --window "$window" 267 166 click 1
        sleep 0.4
        xdotool key --delay 120 ctrl+a ctrl+c
        sleep 0.3
        test "$(timeout 3 xclip -selection clipboard -o)" = $'東京\n丸の内'
        xdotool key --delay 120 End 2 ctrl+a ctrl+c
        sleep 0.3
        test "$(timeout 3 xclip -selection clipboard -o)" = $'東京\n丸の内2'
        xdotool key Escape
    fi
    cmp "$scratch/input.png" "$scratch/book.png"
else
    source scripts/verify-roster-edit.sh
fi
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$scratch/book.xlsx" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
