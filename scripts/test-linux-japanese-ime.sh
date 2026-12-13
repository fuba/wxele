#!/usr/bin/env bash
# Integration test only. Requires Xvfb, dbus-run-session, xdotool, xclip, bundled fonts, fcitx5 with XIM and Anthy.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' dbus-run-session -- bash -s -- "$@" <<'ISOLATED'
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
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; if [[ -n ${fpid:-} ]]; then fcitx5-remote -e || true; wait "$fpid" || true; fi; rm -rf -- "$scratch"' EXIT
export HOME="$scratch/home" XDG_RUNTIME_DIR="$scratch/runtime" XDG_DATA_HOME="$scratch/data" XDG_CACHE_HOME="$scratch/cache"
mkdir -p "$HOME" "$XDG_CONFIG_HOME/fcitx5" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
cat >"$XDG_CONFIG_HOME/fcitx5/profile" <<'PROFILE'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=anthy

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=anthy
Layout=

[GroupOrder]
0=Default
PROFILE
export XMODIFIERS=@im=fcitx LC_ALL=C.UTF-8
fcitx5 --disable=wayland,waylandim,spell,notifications,notificationitem,clipboard,ibusfrontend,kimpanel >"$scratch/ime.log" 2>&1 &
fpid=$!
for attempt in {1..50}; do
    if fcitx5-remote -q >/dev/null 2>&1; then break; fi
    sleep 0.1
done
kill -0 "$fpid" || { cat "$scratch/ime.log"; exit 1; }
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
printf '開始日,終了日,日数,備考\n' >"$scratch/source.csv"
launch "$scratch/source.csv"
keys ctrl+Home
fcitx5-remote -s anthy
sleep 0.4
keys t o u Escape
fcitx5-remote -c
keys Down
compose_tokyo() {
    fcitx5-remote -s anthy
    sleep 0.4
    [[ $(fcitx5-remote) == 2 ]]
    keys t o u k y o u space Return
    sleep 0.4
    fcitx5-remote -c
    # The first Return accepts the IME candidate. Only this one moves down.
    keys Return
}
compose_tokyo
keys F2
compose_tokyo
xdotool type --delay 100 '123'
keys Return ctrl+s
for attempt in {1..60}; do
    [[ -s $scratch/book.xlsx ]] && break
    sleep 0.15
done
"$binary" --inspect "$scratch/book.xlsx" > "$scratch/result"
python3 - "$scratch/result" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
values = {key: cell["input"] for key, cell in cells.items()}
print(values)
assert values["A1"] == "開始日"
assert [values.get(f"A{i}") for i in range(2, 5)] == ["東京", "東京", "123"]
PY

# Start with a saved workbook and correct an existing name before applying
# furigana and sorting. The original CSV must stay unchanged.
stop
printf "氏名,よみ,住所\n旧姓,やまだ,서울\n佐藤,さとう,Việt🦀\n青木,あおき,上海\n" >"$scratch/input.csv"
cp "$scratch/input.csv" "$scratch/original"
mv "$scratch/book.xlsx" "$scratch/entry.xlsx"
launch "$scratch/input.csv"
keys ctrl+s
sleep 1
stop
launch "$scratch/book.xlsx" --ribbon データ
keys ctrl+Home Down
fcitx5-remote -s anthy
sleep 0.4
keys y a m a d a space Return
fcitx5-remote -c
keys Return
keys ctrl+s
sleep 1
stop
launch "$scratch/book.xlsx" --ribbon データ
table_offset=121
source scripts/verify-roster-edit.sh
# A default row must still be able to grow after XLSX save and reopen.
python3 - "$scratch/book.xlsx" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read(next(n for n in book.namelist() if n.startswith('xl/worksheets/') and n.endswith('.xml'))))
    defaults = sheet.find("{*}sheetFormatPr")
    assert defaults.get("customHeight", "0") in ("0", "false"), defaults.attrib
    for index in (2, 3, 4):
        row = sheet.find(f".//{{*}}row[@r='{index}']")
        assert float(row.get("ht", "0")) > float(defaults.get("defaultRowHeight")), row.attrib
        assert row.get("customHeight", "0") in ("0", "false"), row.attrib
        print("Ruby row", index, "height", row.get("ht"))
PY
ISOLATED
