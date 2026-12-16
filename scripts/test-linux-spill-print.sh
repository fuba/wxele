#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/spill.xlsx"
kind=${2:-sequence}
folder=${3:-"$scratch/output"}
mkdir "$folder"
python3 -B scripts/compare-spill-print.py create "$kind" "$folder/source.xlsx"
cp "$folder/source.xlsx" "$book"
fonts=()
if [[ -n ${3:-} ]]; then fonts=(--portable-fonts); fi
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
stages=(4 2)
if [[ $kind == chart ]]; then stages+=(edited); fi
for n in "${stages[@]}"; do
    if [[ $n == edited ]]; then
        xdotool key --delay 160 ctrl+Home Right Down Down Down Down 6 0 0 Return
    else
        xdotool key --delay 160 ctrl+Home "$n" Return
    fi
    sleep .5
    xdotool key ctrl+s sleep 1
    cp "$book" "$folder/$n.xlsx"
    "$1" "${fonts[@]}" --export-print "$folder/$n.xlsx" "$folder/$n.pdf"
    "$1" "${fonts[@]}" --render "$folder/$n.xlsx" "$folder/$n.png" --print-layout --page 1
    python3 -B scripts/compare-spill-print.py check "$kind" "$folder/$n.xlsx" "$folder/$n.pdf" "$n"
done
ISOLATED
