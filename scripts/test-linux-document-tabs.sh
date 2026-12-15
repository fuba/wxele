#!/usr/bin/env bash
# Exercise document tabs using only a private display and disposable documents.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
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
expect_title() {
    local title
    for attempt in {1..50}; do
        title=$(xdotool getwindowname "$window")
        if [[ $title == "$1"* ]]; then
            printf '%s\n' "$title"
            return
        fi
        sleep .1
    done
    echo "Expected $1, got $title" >&2
    exit 1
}
for original in examples/見積書.{xlsx,xls} examples/案内状.{docx,doc} examples/紹介.pptx \
    research/compatibility-fixtures/apache-poi/basic_test_ppt_file.ppt; do
    source=${original##*/}
    case "$source" in
        *.xlsx|*.xls) blank=新しいブック ;;
        *.docx|*.doc) blank=新しい文書 ;;
        *.pptx|*.ppt) blank=新しいプレゼンテーション ;;
    esac
    export XDG_STATE_HOME="$scratch/state-$source"
    cp "$original" "$scratch/$source"
    "$binary" --open "$scratch/$source" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    expect_title "$source"
    sleep .7
    if [[ $source == *.docx || $source == *.doc ]]; then
        xdotool mousemove --window "$window" 700 350 click 1
        xdotool key --delay 180 ctrl+Home shift+Right shift+Right shift+Right ctrl+c
        sleep .4
        selected=$(timeout 3 xclip -selection clipboard -o)
        test -n "$selected"
    fi
    xdotool key ctrl+n
    expect_title "$blank"
    xdotool key ctrl+Tab
    expect_title "$source"
    xdotool key ctrl+shift+Tab
    expect_title "$blank"
    xdotool key ctrl+w
    expect_title "$source"
    if [[ $source == *.docx || $source == *.doc ]]; then
        printf 'cleared' | xclip -selection clipboard -i
        sleep .3
        xdotool key ctrl+c
        sleep .4
        actual=$(timeout 3 xclip -selection clipboard -o)
        test "$actual" = "$selected"
        echo "Restored ${#actual} characters"
    fi
    if [[ $source == *.xlsx ]]; then
        xdotool key --delay 180 ctrl+Home Down Down
        xdotool type --delay 100 'Draft'
        xdotool key Return
        expect_title "$source *"
        xdotool key --delay 260 ctrl+w ctrl+n ctrl+Tab
        sleep .4
        expect_title "$source *"
        xdotool key --delay 260 Escape ctrl+n
        expect_title "$blank"
        xdotool key ctrl+w
        expect_title "$source *"
        xdotool key --delay 180 ctrl+Home Down Down ctrl+c
        sleep .4
        actual=$(timeout 3 xclip -selection clipboard -o)
        echo "A3: $actual"
        # The title is merged across A3:D3. Clipboard TSV retains all four cells.
        test "$actual" = $'Draft\t\t\t'
    fi
    stop
    cmp "$original" "$scratch/$source"
done
ISOLATED
