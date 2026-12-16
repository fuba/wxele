#!/usr/bin/env bash
set -euo pipefail
xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '地域,金額\n大阪,500\n東京,1000\n大阪,900\n東京,3000\n' >"$scratch/input.csv"
# Automate the output path only; all selection and file writes use Wxele.
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.pdf) echo "$TABLE_TEST_OUTPUT/result.pdf"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
"$1" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1522 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click "${3:-1}"
    sleep 0.45
}
click 165 299
xdotool keydown ctrl sleep .2
click 165 244
xdotool keyup ctrl
click 238 16
click 1461 55
click 1435 181
click 1147 80
for i in {1..40}; do
    if test -s "$scratch/result.pdf"; then break; fi
    sleep 0.1
done
python3 - "$scratch/result.pdf" <<'PY'
from pathlib import Path
import runpy, sys
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(sys.argv[1]))
texts = ["".join(op for op in page if isinstance(op, str)) for page in pages]
assert len(texts) == 2, texts
for text, expected, other in zip(texts, ("900","500"), ("500","900")):
    assert expected in text and other not in text, text
    assert all(v not in text for v in ["大阪","東京","1000","3000"]), text
print("Selected B4 then B2, two pages in selection order")
PY
# Compare with independent single-range output, including repeated headings.
python3 - "$scratch/titles.csv" <<'PY'
import sys
with open(sys.argv[1], "w") as f:
    f.write('Left,Count,Excluded,Right,Total\n')
    for i in range(1,141):
        f.write(f'L{i},{i},GAP,R{i},{2*i}\n')
PY
for area in A1:B141 D1:E141 'D1:E141,A1:B141'; do
    "$1" --export-print "$scratch/titles.csv" "$scratch/${area//:/}.pdf" \
        --selection "$area" --selection-scale actual --selection-repeat-rows 1
done
python3 - "$scratch" <<'PY'
import runpy, sys
from pathlib import Path
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
root = Path(sys.argv[1])
right, left, both = [pages(root / (name + ".pdf")) for name in ("D1E141", "A1B141", "D1E141,A1B141")]
assert len(left) > 1 and len(right) > 1 and right + left == both
for group, title in ((right, "Right"), (left, "Left")):
    for page in group:
        text = "".join(op for op in page if isinstance(op, str))
        assert title in text and "GAP" not in text, text
print("Repeated headings and print order matched across", len(both), "pages")
PY
ISOLATED
