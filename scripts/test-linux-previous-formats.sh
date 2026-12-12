#!/usr/bin/env bash
set -euo pipefail
# Supply a directory containing edited.{xls,xlsx,doc,docx,ppt,pptx}.
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
for ext in xlsx xls docx doc pptx ppt; do
    source_file="$2/edited.$ext"
    file="$scratch/check.$ext"
    cp -- "$source_file" "$file"
    export XDG_STATE_HOME="$scratch/state-$ext"
    "$binary" --open "$file" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    sleep 1
    xdotool key ctrl+s
    for attempt in {1..60}; do
        sleep 0.15
        copies=("$XDG_STATE_HOME"/wxele/previous/*."$ext")
        if [[ -f ${copies[0]} ]]; then break; fi
    done
    [[ ${#copies[@]} == 1 ]]
    cmp "$source_file" "${copies[0]}"
    "$binary" --inspect "$file" >/dev/null
    "$binary" --inspect "${copies[0]}" >/dev/null
    stop
    echo "$ext: previous bytes match, both files reopen"
done
ISOLATED
