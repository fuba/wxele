#!/usr/bin/env bash
set -euo pipefail
export SLIDE_SCREEN=$(mktemp -d)
trap 'rm -rf -- "$SLIDE_SCREEN"' EXIT
xvfb-run -a -s "-screen 0 1600x1050x24 -nolisten tcp -fbdir $SLIDE_SCREEN" bash -s -- "$@" <<'ISOLATED'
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
preview_pixels() {
    # Only the right pane of our isolated X server. Exclude title input,
    # window chrome, status and the divider.
    python3 - "$SLIDE_SCREEN/Xvfb_screen0" "$1" <<'PY'
import struct, sys
from pathlib import Path
image = Path(sys.argv[1]).read_bytes()
header = struct.unpack(">25I", image[:100])
assert header[11] == 32 and header[4] >= 1280 and header[5] >= 800
start = header[0] + header[19] * 12
pixels = b"".join(image[start+y*header[12]+580*4:start+y*header[12]+1260*4] for y in range(230, 755))
Path(sys.argv[2]).write_bytes(pixels)
PY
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
    preview_pixels "$scratch/before"
    keys ctrl+v
    sleep .8
    preview_pixels "$scratch/after"
    python3 - "$scratch/before" "$scratch/after" <<'PY'
from pathlib import Path
import sys
before, after = [Path(path).read_bytes() for path in sys.argv[1:]]
changed = sum(before[i:i+4] != after[i:i+4] for i in range(0, len(before), 4))
assert changed > 100, f"Slide preview did not update: {changed} changed pixels"
print("Title edit updated the preview:", changed, "pixels changed")
PY
    # Navigating after a title edit must not redirect Undo/Redo to the last slide.
    keys Escape Page_Down
    check_title "$second"
    keys Escape ctrl+z
    keys ctrl+a ctrl+c
    test "$(timeout 3 xclip -selection clipboard -o)" = "$first"
    keys Escape Page_Down ctrl+y
    keys ctrl+a ctrl+c
    test "$(timeout 3 xclip -selection clipboard -o)" = 東京会議
    # Replace a body selection. Undo must return to the original selection,
    # even when the user has since navigated to the following slide.
    xdotool mousemove --window "$window" 140 330 click 1
    keys ctrl+a ctrl+c
    body=$(timeout 3 xclip -selection clipboard -o)
    test -n "$body" && test "$body" != 東京会議 || exit 1
    printf '修正版😀' | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep .2
    keys ctrl+v Escape Page_Down ctrl+z
    keys ctrl+c
    test "$(timeout 3 xclip -selection clipboard -o)" = "$body"
    keys ctrl+y
    keys shift+Home ctrl+c
    test "$(timeout 3 xclip -selection clipboard -o)" = 修正版😀
    keys ctrl+z
    echo "Title and body history restored the edited slide and selection ($ext)"
    keys Escape ctrl+s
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
