#!/usr/bin/env bash
set -euo pipefail
unset DISPLAY WAYLAND_DISPLAY
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book=examples/売上月報.xlsx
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
"$1" --open "$book" --preview &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.15
    xdotool click "${3:-1}"
    sleep 0.45
}
export_choice() {
    click 598 29
    click 523 "$1"
    sleep .6
    click 107 23
    for i in {1..60}; do
        if [[ -s "$scratch/result.pdf" ]]; then break; fi
        sleep .15
    done
    mv "$scratch/result.pdf" "$scratch/$2.pdf"
    sleep .6
}
click 1049 29
click 970 114
export_choice 58 all
export_choice 112 active
export_choice 85 inverse
export_choice 58 restored
"$1" --export-print "$book" "$scratch/book.pdf"
"$1" --export-print "$book" "$scratch/detail.pdf" --sheet 明細
"$1" --export-print "$book" "$scratch/summary.pdf" --sheet 月報
python3 - "$scratch" <<'CHECK'
from pathlib import Path
import runpy, sys
pages = runpy.run_path('scripts/compare-business-prints.py')['print_pages']
root = Path(sys.argv[1])
for chosen, reference, count in [('all','book',3), ('active','detail',2), ('inverse','summary',1)]:
    actual = pages(root / (chosen + '.pdf'))
    assert len(actual) == count, (chosen, len(actual))
    assert actual == pages(root / (reference + '.pdf')), chosen
    print(chosen, count, 'pages matched')
assert pages(root / "restored.pdf") == pages(root / "book.pdf")
CHECK
ISOLATED
