#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export OUT="${2:-$scratch}" PATH="$scratch:$PATH"
mkdir -p "$OUT"
OUT=$(realpath "$OUT")
for ext in xlsx pdf png; do test ! -e "$OUT/請求書.$ext"; done
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$OUT/請求書.xlsx"
PICKER
chmod +x "$scratch/zenity"
ext=${3:-xlsx}
ribbon=ファイル
amount=143000
if [[ ${4:-} == detail || ${4:-} == pages || ${4:-} == compact || ${4:-} == context ]]; then
    ribbon=セルの書式
    amount=143330
    if [[ $4 == pages ]]; then amount=147400; fi
    if [[ $4 == compact ]]; then amount=33000; fi
fi
if [[ ${4:-} == calculated ]]; then
    ribbon=ホーム
    amount=176000
fi
cp "examples/見積書.$ext" "$scratch/source.$ext"
"$1" --open "$scratch/source.$ext" --ribbon "$ribbon" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
if [[ ${4:-} == calculated ]]; then
    edit() {
        xdotool mousemove --window "$window" 63 167 sleep .25 click 1 sleep .25 key ctrl+a
        xdotool type --delay 90 "$1"
        xdotool key Return
        sleep .45
        xdotool type --delay 100 "$2"
        xdotool key Return
        sleep .5
    }
    edit A14 'ITEM-02'
    edit B14 'Annual maintenance and emergency inspection for the Tokyo office equipment'
    edit C14 '=2+4'
    edit E14 '=30000/2'
    edit C24 '=10/100'
    xdotool mousemove --window "$window" 242 16 sleep .25 click 1
    sleep .6
fi
if [[ ${4:-} == detail || ${4:-} == pages || ${4:-} == compact || ${4:-} == context ]]; then
    click() {
        xdotool mousemove --window "$window" "$1" "$2"
        sleep 0.22
        xdotool click 1
        sleep 0.45
    }
    jump() {
        click 54 188
        xdotool key ctrl+a
        xdotool type "$1"
        xdotool key Return
        sleep 0.4
    }
    case $4 in
        pages) jump A23:A62 ;;
        compact) jump A14:A22 ;;
        *) jump A23 ;;
    esac
    if [[ $4 == context ]]; then
        xdotool mousemove --window "$window" 20 250 click 3
        sleep 0.5
        click 95 370
    else
        click 1440 106
        click 1440 106
        click 1440 106
    fi
    if [[ $4 == compact ]]; then
        click 690 118
    else
        if [[ $4 != context ]]; then click 767 62; fi
        jump B23
        if [[ $4 == pages ]]; then
            printf '追加作業%02d　東京営業所向け設備の定期点検および交換作業　完了報告書\t1\t件\t100\n' {1..40}
        else
            printf '追加作業\t3\t件\t100'
        fi | xclip -selection clipboard -silent 2>"$scratch/clip.log"
        sleep 0.2
        xdotool key ctrl+v
        sleep 0.8
    fi
    click 242 16
fi
xdotool mousemove --window "$window" 368 85
sleep 0.3
xdotool click 1
sleep 1
xdotool getwindowname "$window" | grep 請求書
xdotool key ctrl+s
for attempt in {1..40}; do
    test ! -s "$OUT/請求書.xlsx" || break
    sleep 0.1
done
"$1" --inspect "$OUT/請求書.xlsx" >"$scratch/book.json"
grep -Fq "\"value\": \"$amount\"" "$scratch/book.json"
if [[ ${4:-} == detail || ${4:-} == pages || ${4:-} == context ]]; then
    grep -Fq "追加作業" "$scratch/book.json"
fi
grep -Fq "お支払期限　未入力" "$scratch/book.json"
grep -Fq "企画・構成" "$scratch/book.json"
cmp "examples/見積書.$ext" "$scratch/source.$ext"
"$1" --render "$OUT/請求書.xlsx" "$OUT/請求書.png" --print-layout
if [[ ${4:-} == calculated ]]; then
    "$1" --export-print "$OUT/請求書.xlsx" "$OUT/請求書.pdf" | grep '^1 pages,'
    python3 -B - "$scratch/book.json" "$OUT/請求書.pdf" <<'CHECK'
from pathlib import Path
import json, runpy, sys
sheet = json.loads(Path(sys.argv[1]).read_text())["content"]["Sheets"][0]
cells = sheet["cells"]
assert sheet["heights"]["14"] > 27, sheet["heights"]
assert cells["B14"]["style"]["wrap"]
for ref, expected in [('A14', 'ITEM-02'), ('C14', '6'), ('E14', '15000'), ('C24', '0.1')]:
    print(ref, cells[ref]['input'])
    assert cells[ref]['input'] == expected
assert cells['F14']['input'].startswith('=') and cells['F14']['value'] == '90000'
assert cells['C9']['value'] == '176000'
ops = list(runpy.run_path("scripts/compare-business-prints.py")["commands"](Path(sys.argv[2])))
text = ''.join(op for op in ops if isinstance(op, str))
assert '176,000' in text and 'ITEM-02' in text, text
assert all(word in text for word in ('Annual', 'inspection', 'equipment')), text
CHECK
fi
if [[ ${4:-} == pages || ${4:-} == compact ]]; then
    "$1" --export-print "$OUT/請求書.xlsx" "$OUT/請求書.pdf"
    python3 -B - "$OUT/請求書.pdf" "$4" <<'CHECK'
import runpy, sys
from pathlib import Path
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
pages = []
for op in commands(Path(sys.argv[1])):
    if isinstance(op, tuple) and op[0] == "page":
        pages.append("")
    elif isinstance(op, str):
        pages[-1] += op
if sys.argv[2] == "compact":
    assert len(pages) == 1, pages
    assert all(label in pages[0] for label in ["企画・構成", "33,000", "消費税", "お振込先"]), pages
    assert not any(label in pages[0] for label in ["デザイン制作", "印刷・製本"]), pages
    print("Single-item invoice verified")
    sys.exit(0)
assert len(pages) >= 2, pages
assert all(page.count("品名・内容") == 1 for page in pages), pages
assert "".join(pages).count("完了報告書") == 40, pages
for n in range(1, 41):
    assert "".join(pages).count(f"追加作業{n:02}") == 1, pages
for label in ["追加作業40", "小計", "消費税", "147,400", "お振込先"]:
    assert label in pages[-1], pages
print("Repeated headings, 40 added items, totals and payment details verified")
CHECK
else
    "$1" --export-print "$OUT/請求書.xlsx" "$OUT/請求書.pdf" | grep '^1 pages,'
fi
grep -aFq "/MediaBox [0 0 595.28 841.89]" "$OUT/請求書.pdf"
ISOLATED
