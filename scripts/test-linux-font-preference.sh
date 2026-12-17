#!/usr/bin/env bash
set -euo pipefail
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
cp "$1" "$scratch/wxele"
fonts="$(dirname "$1")/fonts"
if [[ ! -d "$fonts" ]]; then fonts=artifacts/release-fonts; fi
test -d "$fonts"
ln -s "$(realpath "$fonts")" "$scratch/fonts"
export scratch
xvfb-run -a -s "-screen 0 1600x1050x24 -nolisten tcp -fbdir $scratch" bash -s <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
pref="$XDG_STATE_HOME/wxele/portable-fonts"
close_app() {
    kill "$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
}
launch() {
    "$scratch/wxele" --open examples/見積書.xlsx --ribbon 表示 &
    app=$!
    trap close_app EXIT
    window=$(timeout 20 xdotool search --sync --onlyvisible --pid "$app" | head -1)
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 2
    cp "$scratch/Xvfb_screen0" "$scratch/$1"
}
launch normal
test ! -f "$pref"
toggle() {
    xdotool mousemove --window "$window" 1302 65
    sleep 0.3
    xdotool click 1
    for attempt in {1..50}; do
        if [[ -f $pref && $(cat "$pref") == "$1" ]]; then break; fi
        sleep 0.1
    done
    xdotool mousemove --window "$window" 600 400
    test "$(cat "$pref")" = "$1"
}
toggle true
close_app
launch portable
toggle false
close_app
launch restored
# Compare just the current mode line, separate from the saved preference.
for phase in normal portable restored; do
    perl -0777 -ne '
        @h=unpack("N25",$_); $offset=$h[0]+12*$h[19];
        for $y (39..52) { print substr($_,$offset+$h[12]*$y+1296*4,112*4); }
    ' "$scratch/$phase" >"$scratch/$phase.label"
done
test -s "$scratch/normal.label"
cmp "$scratch/normal.label" "$scratch/restored.label"
if cmp -s "$scratch/normal.label" "$scratch/portable.label"; then
    echo "Font mode did not change on restart." >&2
    exit 1
fi
echo "Verified standard, portable and restored font modes."
ISOLATED
