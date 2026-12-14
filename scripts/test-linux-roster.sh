#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.xlsx"; exit 0 ;;
        --filename=*.tsv) echo "$TABLE_TEST_OUTPUT/table.tsv"; exit 0 ;;
        --filename=*.csv) echo "$TABLE_TEST_OUTPUT/table.csv"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
roster_mode=${2:-basic}
if [[ $roster_mode == names ]]; then
    printf '氏名,よみ,住所\n山田　花子,やまだ はなこ,서울\n佐藤 一郎,さとう　いちろう,Việt🦀\n青木　優,あおき ゆう,上海\n' >"$scratch/input.csv"
else
    printf "氏名,よみ,住所\n山田,やまだ,서울\n佐藤,さとう,Việt🦀\n青木,あおき,上海\n" >"$scratch/input.csv"
fi
cp "$scratch/input.csv" "$scratch/original"
"$binary" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
source scripts/verify-roster-edit.sh
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$scratch/book.xlsx" >"$WXELE_WORKFLOW_COPY")
fi
ISOLATED
