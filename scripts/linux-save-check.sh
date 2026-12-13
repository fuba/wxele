# Source only from the isolated Xvfb workflows. The application replaces the
# destination atomically. Wait for that replacement and the clean window title
# before any inspector, second edit or export reads the result.
save_changed_workbook() {
    local path=$1 before current title deadline
    before=
    if [[ -e $path ]]; then
        before=$(stat -c '%d:%i:%y:%s' -- "$path") || return 1
    fi
    xdotool key --delay 80 ctrl+s
    deadline=$((SECONDS + 15))
    while (( SECONDS < deadline )); do
        kill -0 "$app" 2>/dev/null || { echo "Application exited while saving $path" >&2; return 1; }
        current=$(stat -c '%d:%i:%y:%s' -- "$path" 2>/dev/null) || current=
        if [[ -n $current && $current != "$before" ]]; then
            title=$(xdotool getwindowname "$window") || return 1
            if [[ $title != *' * — '* && -s $path ]]; then return 0; fi
        fi
        sleep 0.1
    done
    echo "Save did not complete for $path (window: $(xdotool getwindowname "$window"))" >&2
    return 1
}
