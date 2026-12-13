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
name=ExcelPivotTableSample.xlsx
expected=$(awk -v f="$name" '$2==f {print tolower($4)}' "$src/README.md")
echo "$expected  $src/$name" | sha256sum -c -
out=${2:-$scratch}
mkdir -p "$out"
book=$out/duplicate.xlsx
test ! -e "$book" && test ! -L "$book" || exit 1
cp "$src/$name" "$book"
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
"$binary" --open "$book" --ribbon 挿入 &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.35
}
select_cell() {
    click 63 167
    xdotool key ctrl+a
    xdotool type --delay 100 "$1"
    xdotool key Return
    sleep 0.4
    xdotool key ctrl+c
    sleep 0.4
    value=$(timeout 3 xclip -selection clipboard -o)
    echo "$1 expected $2, copied $value"
    test "$value" = "$2"
}
# The fixture opens on its third sheet, which uses a table as its source.
select_cell B6 44
click 200 65
sleep 0.8
select_cell B6 44
xdotool key --delay 350 ctrl+Page_Up ctrl+Page_Up ctrl+Page_Up
sleep 0.5
select_cell F2 11
xdotool key --delay 160 8 8 Return
sleep 0.6
xdotool key --delay 350 ctrl+Page_Down ctrl+Page_Down ctrl+Page_Down
sleep 0.5
select_cell B6 44
xdotool key shift+F5
sleep 1
select_cell B6 121
save_changed_workbook "$book"
"$binary" --inspect "$book" >"$scratch/reopened.json"
python3 - "$book" "$scratch/reopened.json" <<'CHECK'
import json, posixpath, sys, zipfile, xml.etree.ElementTree as ET
sheets=json.load(open(sys.argv[2],encoding="utf8"))["content"]["Sheets"]
assert len(sheets)==4 and sheets[3]["name"]=="Tabelle3 (2)"
assert [sheets[i]["cells"]["B6"]["value"] for i in (2,3)]==["44","121"]
with zipfile.ZipFile(sys.argv[1]) as archive:
    def xml(path):
        return ET.fromstring(archive.read(path))
    def targets(path,kind):
        folder,filename=posixpath.split(path)
        links=xml(posixpath.join(folder,"_rels",filename+".rels"))
        return {r.get("Id"):posixpath.normpath(posixpath.join(folder,r.get("Target"))).lstrip("/")
                for r in links if r.get("Type").endswith("/"+kind)}
    def only(path,kind):
        (dest,)=targets(path,kind).values()
        return dest
    book="xl/workbook.xml"
    rid="{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
    definitions=targets(book,"pivotCacheDefinition")
    caches={c.get("cacheId"):definitions[c.get(rid)] for c in xml(book).find("{*}pivotCaches")}
    assert len(caches)==len(set(caches.values()))==3
    seen=set()
    for sheet,expected in zip(list(xml(book).find("{*}sheets"))[2:],(11,88),strict=True):
        part=targets(book,"worksheet")[sheet.get(rid)]
        pivot=only(part,"pivotTable")
        cache=only(pivot,"pivotCacheDefinition")
        assert caches[xml(pivot).get("cacheId")]==cache
        records=only(cache,"pivotCacheRecords")
        assert not seen.intersection((pivot,cache,records))
        seen.update((pivot,cache,records))
        assert float(xml(records)[0][1].get("v"))==expected
        print(sheet.get("name"),pivot,cache,records,expected)
CHECK
# A separate session can still refresh both copies from the common source.
kill "$app"
wait "$app" || true
app=
export XDG_STATE_HOME="$scratch/second-session"
"$binary" --open "$book" --ribbon データ &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool key --delay 150 ctrl+shift+F5
sleep 1
save_changed_workbook "$book"
"$binary" --inspect "$book" >"$scratch/all.json"
python3 - "$scratch/all.json" <<'CHECK'
import json,sys
sheets=json.load(open(sys.argv[1],encoding="utf8"))["content"]["Sheets"]
values=[sheets[i]["cells"]["B6"]["value"] for i in (2,3)]
print("Refresh all after reopening:",values)
assert values==["121","121"]
CHECK
# Change only the duplicate's value field from sum to count.
xdotool windowsize --sync "$window" 1460 720
sleep 1
select_cell B5 33
click 1219 68
for step in 1 2 3; do click 1441 88; done
click 464 70
click 357 131
sleep 0.8
save_changed_workbook "$book"
"$binary" --inspect "$book" >"$scratch/count.json"
python3 - "$scratch/count.json" <<'CHECK'
import json, sys
sheets=json.load(open(sys.argv[1],encoding="utf8"))["content"]["Sheets"]
values=[sheets[i]["cells"]["B6"]["value"] for i in (2,3)]
print("Change the copied pivot to count:",values)
assert values==["121","2"]
CHECK
ISOLATED
