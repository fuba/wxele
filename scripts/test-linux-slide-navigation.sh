#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
keys() {
    xdotool key --delay 180 "$@"
    sleep 0.35
}
check_title() {
    printf 'unselected' | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    keys F2 ctrl+c
    actual=$(timeout 3 xclip -selection clipboard -o)
    echo "$actual"
    test "$actual" = "$1"
}
for ext in pptx ppt; do
    file="$scratch/slides.$ext"
    if [[ $ext == pptx ]]; then
        src=examples/紹介.pptx
        first=Wxele
        second=最初のステップ
    else
        src=research/compatibility-fixtures/apache-poi/basic_test_ppt_file.ppt
        first='This is a test title'
        second='This is the title on page 2'
    fi
    cp "$src" "$file"
    export XDG_STATE_HOME="$scratch/state-$ext"
    "$binary" --open "$file" --ribbon ホーム &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 800
    sleep 1
    # A double click opens text mode without replacing anything.
    xdotool mousemove --window "$window" 650 450 click --repeat 2 --delay 100 1
    sleep 0.6
    xdotool mousemove --window "$window" 128 205 click 1
    keys ctrl+a ctrl+c
    test "$(timeout 3 xclip -selection clipboard -o)" = "$first"
    keys Escape
    keys Page_Down
    check_title "$second"
    keys Escape
    xdotool mousemove --window "$window" 650 450 click 4
    sleep 0.6
    check_title "$first"
    keys Escape ctrl+End
    check_title "$second"
    keys Escape ctrl+Home
    check_title "$first"
    cmp "$src" "$file"
    if [[ $ext == pptx ]]; then
        keys Escape ctrl+d
        check_title "$first"
    fi
    printf '東京会議' | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep 0.2
    keys ctrl+v Escape ctrl+s
    for attempt in {1..60}; do
        if [[ -s $file ]] && ! cmp -s "$src" "$file"; then break; fi
        sleep 0.15
    done
    stop
    "$binary" --inspect "$file" >"$scratch/after.json"
    python3 - "$scratch/after.json" "$second" "$ext" <<'PY'
import json, sys
titles = [s["title"] for s in json.load(open(sys.argv[1]))["content"]["Slides"]]
expected = ["東京会議", sys.argv[2]]
if sys.argv[3] == "pptx":
    expected.insert(0, "Wxele")
assert titles == expected, titles
PY
done
ISOLATED
