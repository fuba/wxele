#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
export XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
for mode in left right same move release cancel; do
    export XDG_STATE_HOME="$scratch/$mode-state"
    book="$scratch/$mode.xlsx"
    cp examples/売上月報.xlsx "$book"
    "$binary" --open "$book" --ribbon データ &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 720
    sleep 1
    move() {
        xdotool mousemove --window "$window" "$1" 711
        sleep 0.25
    }
    move 217
    if [[ $mode == left || $mode == same || $mode == release || $mode == cancel ]]; then xdotool keydown ctrl; fi
    xdotool mousedown 1
    sleep 0.2
    move 202
    if [[ $mode == right ]]; then xdotool keydown ctrl; fi
    case "$mode" in
        right) move 191 ;;
        same) move 230 ;;
        *) move 167 ;;
    esac
    if [[ $mode == release ]]; then xdotool keyup ctrl; fi
    if [[ $mode == cancel ]]; then xdotool mousemove --window "$window" 300 650; fi
    sleep 0.3
    xdotool mouseup 1
    sleep 0.4
    xdotool keyup ctrl
    sleep 0.7
    xdotool key ctrl+s
    sleep 0.8
    "$binary" --inspect "$book" >"$scratch/book.json"
    python3 - "$mode" "$scratch/book.json" <<'CHECK'
import json,sys
sheets=json.load(open(sys.argv[2],encoding="utf8"))["content"]["Sheets"]
expected={
    "left":["月報 (2)","明細","月報"],
    "right":["明細","月報 (2)","月報"],
    "same":["明細","月報","月報 (2)"],
    "move":["月報","明細"],
    "release":["月報","明細"],
    "cancel":["明細","月報"],
}
names=[s["name"] for s in sheets]
print(sys.argv[1],names)
assert names==expected[sys.argv[1]]
for sheet in sheets:
    if sheet["name"].startswith("月報"):
        assert sheet["cells"]["B5"]["value"]=="30000"
        assert len(sheet["charts"])==1
CHECK
    kill "$app"
    wait "$app" || true
    app=
done
ISOLATED
