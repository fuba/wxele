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
python3 - "$scratch/source.csv" <<'PY'
import csv,sys
with open(sys.argv[1],"w",encoding="utf8",newline="") as file:
    writer = csv.writer(file)
    writer.writerow([f"項目{i}" for i in range(1, 11)])
    for row in range(1, 131):
        writer.writerow([f"R{row:03}C{col:02}" for col in range(1, 11)])
PY
launch "$scratch/source.csv" --ribbon "ページ レイアウト"
book="$scratch/book.xlsx"
check_print() {
    xdotool mousemove --window "$window" "$1" 83
    sleep 0.3
    xdotool click 1
    sleep 0.6
    keys ctrl+s
    sleep 0.7
    "$binary" --inspect "$book" >"$scratch/saved.json"
    "$binary" --export-print "$book" "$scratch/print.pdf"
    python3 - "$scratch" "$2" <<'PY'
import json, pathlib, re, runpy, sys
root = pathlib.Path(sys.argv[1])
mode = sys.argv[2]
settings = json.loads((root / 'saved.json').read_text())['content']['Sheets'][0]['print']
print(mode,settings['fit_width'],settings.get('fit_pages'),settings['scale'])
assert settings['fit_width'] == (mode != 'actual')
if mode != 'actual':
    assert settings['fit_pages'] == [1, int(mode == 'one')]
else:
    assert settings['scale'] == 1
pages = []
for item in runpy.run_path('scripts/compare-business-prints.py')['commands'](root/'print.pdf'):
    if isinstance(item,tuple) and item[0]=='page':
        pages.append([])
    elif isinstance(item,str):
        pages[-1].append(item)
rows = [re.findall(r'R(\d{3})C(\d{2})', ''.join(page)) for page in pages]
assert sorted(pair for page in rows for pair in page) == [
    (f"{r:03}", f"{c:02}") for r in range(1,131) for c in range(1,11)]
if mode == 'one':
    assert len(rows) == 1
elif mode == 'wide':
    assert len(rows) > 1
    for page in rows:
        assert {col for _,col in page} == {f"{c:02}" for c in range(1,11)}
else:
    assert len(rows) > 1 and len({col for _,col in rows[0]}) < 10
PY
}
check_print 647 wide
check_print 732 one
check_print 553 actual
ISOLATED
