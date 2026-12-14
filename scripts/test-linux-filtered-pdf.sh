#!/usr/bin/env bash
set -euo pipefail
for scope in sheet workbook sheet-header workbook-header; do
export WXELE_TEST_SCOPE="$scope"
xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '地域,金額\n大阪,500\n東京,1000\n大阪,900\n東京,3000\n' >"$scratch/input.csv"
# Automate the output path only; all filtering and file writes use Wxele.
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
"$1" --open "$scratch/input.csv" --ribbon ホーム &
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
choose() {
    click "$1" 199 3
    click "$(($1 + 55))" 322
    click "$(($1 + 55))" "$((220 + 34 * $2))"
}
choose 85 7
if [[ $WXELE_TEST_SCOPE == *-header ]]; then
    click 745 16
    click 395 78
    printf '地域,金額\n' >"$scratch/expected.csv"
fi
click 238 16
if [[ $WXELE_TEST_SCOPE == workbook* ]]; then
    click 1461 55
    click 1461 117
fi
click 1194 85
for i in {1..30}; do
    if test -s "$scratch/result.pdf"; then break; fi
    sleep 0.1
done
test -s "$scratch/result.pdf"
printf '東京,1000\n東京,3000\n' >>"$scratch/expected.csv"
"$1" --export "$scratch/expected.csv" "$scratch/expected.pdf"
cmp "$scratch/result.pdf" "$scratch/expected.pdf"
echo "Filtered $WXELE_TEST_SCOPE export matches the two-record PDF byte for byte."
ISOLATED
done
