#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf '地域,金額\n大阪,500\n東京,1000\n大阪,900\n東京,3000\n大阪,500\n' >"$scratch/input.csv"
# Automate the output path only; all filtering and file writes use Wxele.
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.tsv) echo "$TABLE_TEST_OUTPUT/table.tsv"; exit 0 ;;
        --filename=*.csv) echo "$TABLE_TEST_OUTPUT/table.csv"; exit 0 ;;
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
xdotool windowsize --sync "$window" 1280 850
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
check() {
    click "$1" 225
    xdotool key ctrl+c
    sleep 0.35
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Expected $2, copied $result"
    test "$result" = "$2"
}
choose 85 7
check 85 東京
# The Osaka record between the two Tokyo rows must not be copied.
xdotool key --delay 100 shift+Down shift+Right ctrl+c
sleep 0.45
result=$(timeout 3 xclip -selection clipboard -o)
printf 'Filtered clipboard: %s\n' "$result"
test "$result" = $'東京\t1000\n東京\t3000'
# Status bar uses only the selected visible rows. Count includes text.
check_summary() {
    click "$1" 841
    result=$(timeout 3 xclip -selection clipboard -o)
    echo "Summary expected $2, copied $result"
    test "$result" = "$2"
}
check_summary 690 2000
check_summary 745 4
check_summary 803 4000
choose 165 6
check 165 3000
choose 165 1
check 165 1000
# Add Osaka to the existing Tokyo selection, cancel, then apply.
choose 85 4
click 140 424
xdotool key Escape
sleep 0.3
check 85 東京
choose 85 4
click 140 424
click 140 356
check 85 大阪
choose 165 6
check 165 3000
choose 165 1
check 85 大阪
# Remove Osaka again, preserving Tokyo.
choose 85 4
click 140 424
click 140 356
check 85 東京
click 238 16
click 844 85
click 933 85
printf '\357\273\277東京,1000\r\n東京,3000\r\n' >"$scratch/expected"
cmp "$scratch/expected" "$scratch/table.csv"
printf '\357\273\277東京\t1000\r\n東京\t3000\r\n' >"$scratch/expected"
cmp "$scratch/expected" "$scratch/table.tsv"
echo 'CSV and TSV contain exactly the two visible records.'
click 310 16
# Fill the two Tokyo records with one edit. The hidden Osaka row must survive.
click 165 225
xdotool key shift+Down
sleep 0.4
xdotool type --delay 90 '777'
sleep 0.3
xdotool key ctrl+Return
sleep 0.5
click 165 225
xdotool key --delay 150 shift+Down alt+equal
sleep 0.5
check 85 東京
choose 85 0
check 85 地域
click 165 225
xdotool key --delay 100 Down shift+Down shift+Down shift+Down shift+Down ctrl+c
sleep 0.45
result=$(timeout 3 xclip -selection clipboard -o)
printf 'Amounts after Ctrl+Enter: %s\n' "$result"
test "$result" = $'500\n777\n900\n777\n500'
click 165 225
xdotool key --delay 100 Down Down Down Down Down Down ctrl+c
sleep 0.45
result=$(timeout 3 xclip -selection clipboard -o)
printf 'SUM after clearing Tokyo filter: %s\n' "$result"
test "$result" = 1554
ISOLATED
