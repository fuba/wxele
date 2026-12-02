#!/bin/sh
# Register an unpacked Wxele distribution for the current desktop user.
set -eu

data_home=${XDG_DATA_HOME:-}
case "$data_home" in
    /*) ;;
    *) data_home="$HOME/.local/share" ;;
esac
applications="$data_home/applications"
entry="$applications/org.wxele.wxele.desktop"

case "${1:-}" in
    --remove)
        rm -f -- "$entry"
        ;;
    '')
        bundle=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
        executable="$bundle/wxele"
        if [ ! -f "$executable" ] || [ ! -x "$executable" ]; then
            printf '%s\n' 'Run this script from the unpacked Linux distribution.' >&2
            exit 1
        fi
        case "$executable" in
            *'
'*)
                printf '%s\n' 'The distribution path cannot contain a newline.' >&2
                exit 1
                ;;
        esac
        # Escape the desktop-entry string first, then quote the Exec argument.
        quote_exec_arg() {
            printf '%s' "$1" | sed -e 's/\\/\\\\\\\\/g' -e 's/["$`]/\\\\&/g' -e 's/%/%%/g'
        }
        quoted=$(quote_exec_arg "$executable")
        # Keep the path and document names as arguments, never shell source.
        launcher=$(quote_exec_arg 'exec "$@"')
        mkdir -p -- "$applications"
        staging=$(mktemp "$applications/.wxele-XXXXXX")
        trap 'rm -f -- "$staging"' 0
        cat > "$staging" <<EOF
[Desktop Entry]
Type=Application
Name=Wxele
Exec=sh -c "$launcher" wxele "$quoted" %F
Icon=x-office-spreadsheet
Terminal=false
Categories=Office;
MimeType=application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;application/vnd.ms-excel;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/msword;application/vnd.openxmlformats-officedocument.presentationml.presentation;application/vnd.ms-powerpoint;
EOF
        mv -f -- "$staging" "$entry"
        ;;
    *)
        printf '%s\n' 'Usage: sh install-linux-desktop.sh [--remove]' >&2
        exit 2
        ;;
esac

if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$applications" ]; then
    update-desktop-database "$applications"
fi
