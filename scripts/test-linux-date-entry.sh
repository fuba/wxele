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
printf '開始日,終了日,日数,備考\n' >"$scratch/source.csv"
launch "$scratch/source.csv"
enter() {
    xdotool type --delay 100 "$1"
    keys Return
}
keys ctrl+Home Down
enter 2024/2/29
keys Up Right
enter 2024-03-02
keys Up Right
enter '=B2-A2'
keys Up Right
enter "'2024/2/29"
keys ctrl+Home Down Down
enter 2023/2/29
keys ctrl+Home Down Down Down
keys shift+Down
xdotool type --delay 100 '2026/04/01'
keys ctrl+Return
# Reopen the date in the inline editor and replace just the last day digit.
keys ctrl+Home Down Down Down Down F2 End BackSpace
enter 2
# A6:B6 contain clock values. Edit the minutes through F2 before subtracting.
keys ctrl+Home Down Down Down Down Down
enter 9:31
keys Up F2 End BackSpace
enter 0
keys Up Right
enter 18:00:15
keys Up Right
enter '=ROUND((B6-A6)*86400,0)'
keys Up Right
enter '=COUNT(A6:B6)'
# Sum three workdays without wrapping at midnight.
keys ctrl+Home Down Down Down Down Down Down
keys shift+Down shift+Down
xdotool type --delay 100 '8:30'
keys ctrl+Return
keys ctrl+Home Down Down Down Down Down Down
keys shift+Down shift+Down alt+equal
# External TSV, no HTML metadata. Undo and redo the entire block.
keys ctrl+Home
keys Down Down Down Down Down Down Down Down Down Down
printf '令和８年４月１日\t９：３０\t18:00:15\t=COUNT(A11:C11)\n2026-04-02\t8:00\t17:00\t=ROUND((C12-B12)*24,0)' | xclip -selection clipboard -in
keys ctrl+v
keys ctrl+z ctrl+y
keys ctrl+s
book="$scratch/book.xlsx"
for attempt in {1..60}; do
    [[ -s $book ]] && break
    sleep 0.15
done
"$binary" --inspect "$book" >"$scratch/book.json"
"$binary" --export-print "$book" "$scratch/report.pdf"
python3 - "$scratch" <<'PY'
import json, pathlib, sys, runpy
root = pathlib.Path(sys.argv[1])
sheet = json.loads((root/"book.json").read_text())["content"]["Sheets"][0]
cells = sheet["cells"]
print({key:(cell["input"],cell["display"]) for key,cell in cells.items()})
for key,expected in {"A2":"2024/02/29","B2":"2024-03-02","A4":"2026/04/01","A5":"2026/04/02"}.items():
    assert cells[key]["value_type"] == 1 and cells[key]["display"] == expected, key
assert cells["C2"]["value"] == "2"
for key,expected in {"A6":"09:30","B6":"18:00:15"}.items():
    assert cells[key]["value_type"] == 1 and cells[key]["display"] == expected, key
for key in ("A11", "B11", "C11", "A12", "B12", "C12"):
    assert cells[key]["value_type"] == 1, cells[key]
assert cells["D11"]["value"] == "3" and cells["D12"]["value"] == "9"
assert cells["B11"]["display"] == "09:30" and cells["A12"]["display"] == "2026-04-02"
assert cells["A10"]["input"] == "=SUM(A7:A9)"
assert cells["A10"]["display"] == "25:30:00", cells["A10"]
assert cells["D6"]["value"] == "2", cells["D6"]
assert cells["C6"]["value"] == "30615", cells["C6"]
assert cells["D2"]["value_type"] == 2 and cells["D2"]["value"] == "2024/2/29"
assert cells["A3"]["value_type"] == 2 and cells["A3"]["value"] == "2023/2/29"
text = "".join(v for v in runpy.run_path("scripts/compare-business-prints.py")["commands"](root/"report.pdf") if isinstance(v,str))
assert "2026-04-02" in text, text
assert "25:30:00" in text, text
assert "09:30" in text and "18:00:15" in text, text
assert "2024/02/29" in text and "2024-03-02" in text and "2026/04/01" in text and "2026/04/02" in text, text
PY
if [[ -n ${WXELE_TEST_WORKBOOK:-} ]]; then
    (set -C; cat "$scratch/book.xlsx" >"$WXELE_TEST_WORKBOOK")
fi
ISOLATED
