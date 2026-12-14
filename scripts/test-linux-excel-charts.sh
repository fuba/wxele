#!/usr/bin/env bash
set -euo pipefail
export WXELE_SAVE_HELPER="$(dirname "$(realpath "$0")")/linux-save-check.sh"
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source "$WXELE_SAVE_HELPER"
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
src=research/compatibility-fixtures/apache-poi
root=${2:-$scratch}
for name in SimpleChart SimpleScatterChart WithChart; do
    echo "$name"
    source_book="$src/$name.xls"
    expected=$(awk -v f="$name.xls" '$2==f {print tolower($4)}' "$src/README.md")
    echo "$expected  $source_book" | sha256sum -c -
    out="$root/$name"
    mkdir -p "$root"
    mkdir "$out"
    book="$out/edited.xls"
    export XDG_STATE_HOME="$scratch/state-$name" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
    test ! -e "$book" && test ! -L "$book" || exit 1
    cp "$source_book" "$book"
    "$binary" --open "$book" --ribbon ホーム &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
    if [[ $name = WithChart ]]; then
        xdotool mousemove --window "$window" 196 930 click 1
        sleep 0.6
    fi
    xdotool mousemove --window "$window" 63 167
    sleep 0.2
    xdotool click 1
    sleep 0.3
    xdotool key ctrl+a
    xdotool type --delay 100 B2
    xdotool key Return
    sleep 0.4
    case $name in
        SimpleChart) value=4 ;;
        SimpleScatterChart) value=0.5 ;;
        WithChart) value=12 ;;
    esac
    xdotool key ctrl+c
    deadline=$((SECONDS + 5))
    while :; do
        copied=$(timeout 1 xclip -selection clipboard -o 2>/dev/null) || copied=
        if [[ $copied == "$value" ]]; then break; fi
        if (( SECONDS >= deadline )); then
            echo "$name B2 expected $value, copied '$copied'" >&2
            exit 1
        fi
        sleep 0.12
    done
    echo "$copied"
    xdotool key --delay 150 7 7 Return
    sleep 0.5
    save_changed_workbook "$book"
    kill "$app"
    wait "$app" || true
    app=
    if cmp -s "$source_book" "$book"; then echo 'Save failed' >&2; exit 1; fi
    "$binary" --inspect "$source_book" >"$scratch/before.json"
    "$binary" --inspect "$book" >"$scratch/after.json"
    python3 - "$scratch/before.json" "$scratch/after.json" <<'CHECK'
import json, sys
def sheets(path):
    with open(path, encoding="utf-8") as src:
        return json.load(src)["content"]["Sheets"]
before, after = map(sheets, sys.argv[1:])
assert len(before) == len(after)
assert before[0]["cells"]["B2"]["input"] != "77"
assert after[0]["cells"]["B2"]["value"] == "77"
assert any(s["charts"] for s in before)
for i, (a, b) in enumerate(zip(before, after)):
    for k in ("name", "print", "merges", "show_formulas", "show_gridlines"):
        assert a[k] == b[k], (i, k)
    assert a["cells"].keys() == b["cells"].keys()
    for key, cell in a["cells"].items():
        if i == 0 and key == "B2":
            assert cell["style"] == b["cells"][key]["style"]
        else:
            assert cell == b["cells"][key], key
    assert len(a["charts"]) == len(b["charts"])
    for original, saved in zip(a["charts"], b["charts"]):
        # Native source bytes are regenerated when writing BIFF records.
        for chart in (original, saved):
            chart.pop("source_xml", None)
        assert original == saved, a["name"]
CHECK
    sheet=Sheet1
    if [[ $name = WithChart ]]; then sheet=Sheet2; fi
    for version in before after; do
        input=$source_book
        if [[ $version = after ]]; then input=$book; fi
        "$binary" --render "$input" "$out/$version.png" --sheet "$sheet" --chart 1 --print-layout
        "$binary" --export-print "$input" "$out/$version.pdf" --sheet "$sheet" --chart 1 | grep '^1 pages,'
    done
    if cmp -s "$out/before.png" "$out/after.png"; then
        echo "Chart did not respond to B2 edit" >&2
        exit 1
    fi
    echo "Verified $name chart settings, data edit and print output."
done
ISOLATED
