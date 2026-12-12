#!/usr/bin/env bash
set -euo pipefail

# Reuse the formatted 4-column fixture in a private directory and X server.
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book=$scratch/household.xlsx
cp -- "$2" "$book"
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
    # A new state directory forces a real file open rather than session recovery.
    export XDG_STATE_HOME="$scratch/$1"
    "$binary" --open "$book" --ribbon ホーム &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    sleep 1
    xdotool key ctrl+Home
    sleep 0.2
}
paste() {
    printf '%s' "$1" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep 0.1
    xdotool key ctrl+v
    sleep 0.4
}
save_total() {
    xdotool key ctrl+s
    for attempt in {1..30}; do
        sleep 0.15
        "$binary" --inspect "$book" > "$scratch/inspection"
        if grep -Fq "\"display\": \"$1\"" "$scratch/inspection"; then
            echo "Verified total $1"
            return
        fi
    done
    grep -E '"input"|"display"' "$scratch/inspection" >&2
    exit 1
}
launch initial
paste $'日付\t費目\t摘要\t金額\n2026/12/01\t食費\t昼食\t850\n2026/12/02\t交通費\t電車\t320\n2026/12/03\t日用品\t洗剤\t480\n合計\t\t\t=SUM(D2:D4)'
save_total 1650
stop
launch reopened
xdotool key --delay 100 Down Down
paste $'2026/12/04\t交通費\tバス\t230'
save_total 1560
# XLSX stores the calendar date as a number and a display format.
grep -Fq '"display": "2026/12/04"' "$scratch/inspection"
for value in '46360' 'バス' '日用品' '食費' '=SUM(D2:D4)'; do
    if ! grep -Fq "\"input\": \"$value\"" "$scratch/inspection"; then
        echo "Missing value: $value" >&2
        grep -E '"input"|"display"' "$scratch/inspection" >&2
        exit 1
    fi
done
echo 'Verified updated date, Japanese entries and formula after reopening.'
ISOLATED
