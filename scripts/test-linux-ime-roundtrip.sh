#!/usr/bin/env bash
# Integration test only. Requires Xvfb, dbus-run-session, xdotool, xclip, bundled fonts, fcitx5 with XIM and Anthy.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' dbus-run-session -- bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
# Optional fixtures for the Windows/Linux package comparison. Use a new
# directory and retain a file only after the reopen and print checks pass.
output=${2:-}
if [[ -n $output ]]; then mkdir -- "$output"; fi
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
source scripts/linux-ime-session.sh
for ext in xlsx xls docx doc pptx ppt; do
    case "$ext" in
        xls*) src="examples/見積書.$ext" ;;
        doc*) src="examples/案内状.$ext" ;;
        pptx) src=examples/紹介.pptx ;;
        ppt) src=research/compatibility-fixtures/apache-poi/basic_test_ppt_file.ppt ;;
    esac
    file="$scratch/edited.$ext"
    cp "$src" "$file"
    "$binary" --inspect "$file" >"$scratch/before.json"
    export XDG_STATE_HOME="$scratch/state-$ext"
    launch "$file" --ribbon ホーム
    case "$ext" in
        xls*) keys ctrl+Home Down Down F2 ctrl+a ;;
        doc*)
            xdotool mousemove --window "$window" 700 350 click 1
            sleep 0.4
            keys ctrl+Home Down Home shift+End ;;
        ppt*)
            xdotool mousemove --window "$window" 393 111 click 1
            sleep 0.7
            xdotool mousemove --window "$window" 128 205 click 1
            keys ctrl+a ;;
    esac
    fcitx5-remote -s anthy
    sleep 0.4
    [[ $(fcitx5-remote) == 2 ]]
    keys t o u k y o u space Return
    fcitx5-remote -c
    if [[ $ext == xls* ]]; then keys Return; fi
    keys ctrl+s
    for attempt in {1..60}; do
        if [[ -s $file ]] && ! cmp -s "$src" "$file"; then break; fi
        sleep 0.15
    done
    stop
    "$binary" --inspect "$file" >"$scratch/after.json"
    "$binary" --export-print "$file" "$scratch/result.pdf"
    python3 scripts/check-ime-roundtrip.py "$scratch" "$ext"
    if [[ -n $output ]]; then
        (set -C; cat "$file" >"$output/edited.$ext")
    fi
done
ISOLATED
