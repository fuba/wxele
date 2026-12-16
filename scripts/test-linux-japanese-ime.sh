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
source scripts/linux-ime-session.sh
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
keys Return ctrl+Home Down Right F2 equal
# Commit the conversion, then accept the function while Anthy is still on.
fcitx5-remote -s anthy
sleep 0.4
keys g o u k e i space Return
keys Tab
fcitx5-remote -c
xdotool type --delay 120 'A4,77)'
keys Return F2
# Start with a full-width equals and commit hiragana without conversion.
printf '＝' | xclip -selection clipboard -silent 2>"$scratch/clip.log"
keys ctrl+v
fcitx5-remote -s anthy
sleep 0.4
keys h e i k i n n Return
keys Tab
fcitx5-remote -c
xdotool type --delay 120 'A4,77)'
keys Return F2 equal
fcitx5-remote -s anthy
sleep 0.4
keys g o u k e i Return
keys Tab
# Anthy produces a Japanese comma. Convert the draft explicitly, then commit.
keys 1 2 comma 3 shift+0 Return
fcitx5-remote -c
sleep 0.5
xdotool mousemove --window "$window" 1400 166 click 1
sleep 0.5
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
assert values["B4"] == "=SUM(12,3)" and cells["B4"]["value"] == "15"
assert values["B2"] == "=SUM(A4,77)" and cells["B2"]["value"] == "200"
assert values["B3"] == "=AVERAGE(A4,77)" and cells["B3"]["value"] == "100"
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
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$scratch/book.xlsx" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
