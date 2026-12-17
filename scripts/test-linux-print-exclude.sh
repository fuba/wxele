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
[[ $BOOK_EXT == xls || $BOOK_EXT == xlsx ]] || exit 2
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
short=${5:-no}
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
    if [[ $short == yes ]]; then
        xdotool windowsize --sync "$window" 1280 720
    else
        xdotool windowsize --sync "$window" 1460 940
    fi
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
printf '商品,数量,社内用\n鉛筆,12,PRIVATE\n手帳,24,OMIT\n' >"$scratch/source.csv"
if [[ ${3:-} == breaks ]]; then
    printf 'AA,BB,CC,DD,EE\nA2,B2,C2,D2,E2\nA3,B3,C3,D3,E3\nA4,B4,C4,D4,E4\nA5,B5,C5,D5,E5\n' >"$scratch/source.csv"
elif [[ ${3:-} == last-column ]]; then
    printf '月,一月,二月,,\n数量,12,24,,37\n社内用,PRIVATE,OMIT,,\n' >"$scratch/source.csv"
elif [[ ${3:-} == both ]]; then
    printf '月,一月,二月,,,\n数量,12,24,,37,\n,,,,,\n,31,,,51,\n,,,,,PRIVATE\n' >"$scratch/source.csv"
fi
launch "$scratch/source.csv" --ribbon "ページ レイアウト"
keys ctrl+Home shift+Right shift+Right shift+Down shift+Down
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool click 1
    sleep 0.6
}
if [[ ${3:-} == breaks ]]; then
    replay=${4:-}
    if [[ -n $replay ]]; then mkdir -- "$replay"; fi
    # Select B2 and D4 before bringing the heading controls to the front.
    click 167 301
    xdotool keydown ctrl sleep .3 mousemove --window "$window" 340 352 sleep .3 click 1 sleep .4 keyup ctrl
    click 151 119
    click 284 114
    click 624 114
    book="$scratch/book.$BOOK_EXT"
    snapshot() {
        save_changed_workbook "$book"
        if [[ -n $replay ]]; then cp -- "$book" "$replay/$1.$BOOK_EXT"; fi
        "$binary" --export-print "$book" "$scratch/$1.pdf"
        "$binary" --inspect "$book" >"$scratch/$1.json"
    }
    snapshot split
    click 284 114
    snapshot removed
    keys ctrl+z
    snapshot restored
    # Switch back to print range and reopen headings without reselecting cells.
    click 780 119
    click 151 119
    click 284 59
    click 624 59
    snapshot titles
    # Move both breaks to E5 so both title bands must repeat on the last page.
    click 284 114
    click 624 114
    click 425 379
    click 284 114
    click 624 114
    snapshot trailing
    python3 -B - "$scratch" <<'PY'
import json
import runpy
import sys
from pathlib import Path

root = Path(sys.argv[1])
read = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
stages = ("split", "removed", "restored", "titles", "trailing")
for stage in stages:
    settings = json.loads((root / f"{stage}.json").read_text())["content"]["Sheets"][0]["print"]
    repeated = stage in ("titles", "trailing")
    assert settings["repeat_rows"] == ("2:2,4:4" if repeated else ""), stage
    assert settings["repeat_columns"] == ("B:B,D:D" if repeated else ""), stage
    breaks = [4] if stage == "trailing" else [1, 3]
    assert settings["row_breaks"] == ([] if stage == "removed" else breaks), stage
    assert settings["column_breaks"] == breaks, stage
    # Derive each page from the source labels, independent of the layout engine.
    bands = [[1, 2, 3, 4], [2, 4, 5]] if stage == "trailing" else [
        [1], [2, 3], [2, 4, 5] if repeated else [4, 5]
    ]
    rows = [[1, 2, 3, 4, 5]] if stage == "removed" else bands
    expected = []
    for cols in bands:
        for group in rows:
            expected.append("".join(
                letter + (letter if row == 1 else str(row))
                for row in group for letter in ("ABCDE"[col - 1] for col in cols)
            ))
    pages = read(root / f"{stage}.pdf")
    actual = ["".join(op for op in page if isinstance(op, str)) for page in pages]
    assert actual == expected, (stage, actual, expected)
    print(stage, len(pages), "pages verified")
PY
    exit 0
fi
if [[ ${3:-} == multi ]]; then
    # Optional fourth argument: a fresh directory for replaying the saved scopes.
    replay=${4:-}
    if [[ -n $replay ]]; then mkdir -- "$replay"; fi
    # Select quantity first and product second. The internal column stays private.
    xdotool mousemove --window "$window" 164 273 sleep .3 mousedown 1 sleep .3
    xdotool mousemove --window "$window" 164 327 sleep .3 mouseup 1 sleep .5
    xdotool keydown ctrl sleep .3 mousemove --window "$window" 80 273 sleep .3 mousedown 1 sleep .3
    xdotool mousemove --window "$window" 80 327 sleep .4 mouseup 1 sleep .4 keyup ctrl
    click 984 119
    book="$scratch/book.$BOOK_EXT"
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/selected.pdf"
    if [[ -n $replay ]]; then cp -- "$book" "$replay/selected.$BOOK_EXT"; fi
    click 164 301
    xdotool keydown ctrl sleep .3 mousemove --window "$window" 80 301 sleep .3 click 1 sleep .4 keyup ctrl
    click 1193 59
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/excluded.pdf"
    if [[ -n $replay ]]; then cp -- "$book" "$replay/excluded.$BOOK_EXT"; fi
    keys ctrl+z
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/restored.pdf"
    python3 -B - "$scratch" <<'PY'
import pathlib, runpy, sys
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
for stage in ("selected", "excluded", "restored"):
    actual = ["".join(op for op in page if isinstance(op, str))
              for page in pages(pathlib.Path(sys.argv[1]) / (stage + ".pdf"))]
    expected = ["数量", "24", "商品", "手帳"] if stage == "excluded" else ["数量1224", "商品鉛筆手帳"]
    assert actual == expected, (stage, actual)
    print(stage, actual)
PY
    exit 0
fi
if [[ ${3:-} == dimension-keys ]]; then
    keys ctrl+Home shift+Down shift+Right
    click 1078 59
    book="$scratch/book.xlsx"
    save_changed_workbook "$book"
    check_position() {
        "$binary" --export-print "$book" "$scratch/check.pdf"
        python3 -B - "$scratch" "$1" <<'PY'
from pathlib import Path
import runpy, sys, zipfile, xml.etree.ElementTree as ET
root = Path(sys.argv[1])
with zipfile.ZipFile(root/'book.xlsx') as z:
    names = ET.fromstring(z.read('xl/workbook.xml')).findall('.//{*}definedName')
    formula, = [n.text for n in names if n.get('name') == '_xlnm.Print_Area']
    print(formula)
    assert formula.startswith('OFFSET(' + sys.argv[2]), formula
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
text = ''.join(v for v in commands(root/'check.pdf') if isinstance(v,str))
print(text)
assert text == '商品数量社内用鉛筆12PRIVATE手帳24OMIT', text
PY
    }
    keys ctrl+Home shift+space ctrl+shift+equal
    keys ctrl+Home ctrl+space ctrl+KP_Add
    save_changed_workbook "$book"
    check_position '$B$2'
    keys ctrl+Home ctrl+space ctrl+minus
    keys ctrl+Home shift+space ctrl+minus
    save_changed_workbook "$book"
    check_position '$A$1'
    exit 0
fi
if [[ ${3:-} == last-column || ${3:-} == both ]]; then
    if [[ $3 == both ]]; then
        keys ctrl+Home shift+Down shift+Right
        click 1078 59
    else
        keys ctrl+Home shift+Down
        click 1025 59
    fi
    book="$scratch/book.xlsx"
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/before.pdf"
    if [[ $3 == both ]]; then
        keys ctrl+Home Down Down Down 0 Return
    fi
    keys ctrl+Home Right Right Right Right 4 Return
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/after.pdf"
    keys ctrl+Home Right Right Right Right Delete
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/removed.pdf"
    python3 -B - "$scratch" "$3" <<'PY'
from pathlib import Path
import runpy, sys, zipfile, xml.etree.ElementTree as ET
root = Path(sys.argv[1])
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
with zipfile.ZipFile(root/'book.xlsx') as z:
    names = ET.fromstring(z.read('xl/workbook.xml')).findall('.//{*}definedName')
    formula, = [n.text for n in names if n.get('name') == '_xlnm.Print_Area']
    print(formula)
    assert 'LOOKUP(' in formula and 'COLUMN(' in formula and 'ROWS(' in formula
for mode in ['before', 'after', 'removed']:
    text = ''.join(v for v in commands(root/(mode+'.pdf')) if isinstance(v,str))
    print(mode, text)
    expected = '月一月二月4数量122437' if mode == 'after' else '月一月二月数量1224'
    if sys.argv[2] == 'both':
        assert formula.count('LOOKUP(') == 2 and 'COLUMNS(' in formula
        expected += dict(before='', after='03151', removed='031')[mode]
    assert text == expected, text
PY
    exit 0
fi
if [[ ${3:-} == last-row ]]; then
    # Only select the first two headers. The generated range must grow past
    # that row, skip the private column and follow a new entry after a gap.
    keys ctrl+Home shift+Right
    click 966 59
    book="$scratch/book.xlsx"
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/before.pdf"
    keys ctrl+Home Down Down Down Down 0 Return
    save_changed_workbook "$book"
    "$binary" --export-print "$book" "$scratch/after.pdf"
    python3 -B - "$scratch" <<'PY'
from pathlib import Path
import runpy, sys, zipfile, xml.etree.ElementTree as ET
root = Path(sys.argv[1])
commands = runpy.run_path('scripts/compare-business-prints.py')['commands']
with zipfile.ZipFile(root/'book.xlsx') as z:
    names = ET.fromstring(z.read('xl/workbook.xml')).findall('.//{*}definedName')
    formula, = [n.text for n in names if n.get('name') == '_xlnm.Print_Area']
    print(formula)
    assert 'LOOKUP(' in formula and 'COLUMNS(' in formula
for mode, suffix in [('before',''), ('after','0')]:
    text = ''.join(v for v in commands(root/(mode+'.pdf')) if isinstance(v,str))
    print(mode, text)
    assert text == '商品数量鉛筆12手帳24'+suffix, text
PY
    exit 0
fi
click 984 119
# Repeating row 1 would bring excluded cells back onto the printed page.
keys ctrl+p
sleep 0.7
click 485 79
click 485 137
keys ctrl+p
click 23 270
click 1193 59
book="$scratch/book.$BOOK_EXT"
save_changed_workbook "$book"
"$binary" --inspect "$book" > "$scratch/guarded.json"
python3 - "$scratch/guarded.json" <<'PY'
import json,sys
settings=json.load(open(sys.argv[1],encoding="utf8"))["content"]["Sheets"][0]["print"]
assert settings["repeat_rows"] == "1:1", settings["repeat_rows"]
assert settings["range"] == "A1:C3", settings["range"]
print("Repeated heading protected from exclusion.")
PY
click 255 243
click 1193 59
save_changed_workbook "$book"
"$binary" --inspect "$book" > "$scratch/result.json"
"$binary" --export-print "$book" "$scratch/filtered.pdf"
python3 - "$scratch" <<'PY'
import json, pathlib, runpy, sys
root = pathlib.Path(sys.argv[1])
sheet = json.loads((root / "result.json").read_text())["content"]["Sheets"][0]
assert sheet["print"]["range"] == "A1:B3", sheet["print"]["range"]
assert sheet["cells"]["C2"]["display"] == "PRIVATE"
ops = list(runpy.run_path("scripts/compare-business-prints.py")["commands"](root / "filtered.pdf"))
text = "".join(x for x in ops if isinstance(x, str))
assert all(s in text for s in ("商品","鉛筆","手帳","12","24")), text
assert all(s not in text for s in ("社内用","PRIVATE","OMIT")), text
print("Saved workbook keeps column C, printed output includes only columns A and B.")
PY
ISOLATED
