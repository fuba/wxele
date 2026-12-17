#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
binary=$1
export XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
duplicate_and_edit() {
    "$binary" --open "$book" --ribbon 挿入 &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1280 840
    sleep 1
    xdotool mousemove --window "$window" 200 65 click 1
    sleep 1
    xdotool mousemove --window "$window" 63 167
    sleep 0.2
    xdotool click 1
    sleep 0.3
    xdotool key ctrl+a
    xdotool type --delay 100 "$1"
    xdotool key Return
    sleep 0.4
    if [[ $1 == B14 ]]; then
        xdotool key ctrl+bracketleft
        sleep 0.5
    fi
    xdotool key ctrl+c
    sleep 0.4
    test "$(timeout 3 xclip -selection clipboard -o | tr -d ,)" = "$2"
    xdotool key --delay 180 6 Return
    sleep 0.5
    xdotool key ctrl+s
    for i in {1..40}; do
        sleep 0.15
        if ! cmp -s "$source_book" "$book"; then break; fi
    done
    if cmp -s "$source_book" "$book"; then
        echo 'Sheet copy save timed out' >&2
        exit 1
    fi
    kill "$app"
    wait "$app" || true
    app=
}
if [[ ${2:-} == print-names ]]; then
    export XDG_STATE_HOME="$scratch/state-names"
    source_book="$scratch/template.xlsx"
    book="$scratch/monthly.xlsx"
    python3 - "$source_book" <<'PY'
import sys, zipfile
with zipfile.ZipFile("examples/見積書.xlsx") as src, zipfile.ZipFile(sys.argv[1], "x") as dst:
    for path in src.namelist():
        data = src.read(path)
        if path == "xl/workbook.xml":
            data = data.replace(b'localSheetId="0"', b'localSheetId=" 0 " hidden="1" comment="Area"')
            data = data.replace(b"</definedNames>", """
<definedName name="_xlnm.Print_Titles" localSheetId=" 0 " hidden="1" comment="表題">'見積書'!$1:$3</definedName>
<definedName name="Quantity" localSheetId=" 0 ">'見積書'!$C$14</definedName>
<definedName name="OriginalQuantity">'見積書'!$C$14</definedName>
</definedNames>""".encode())
        if path == "xl/worksheets/wxele-sheet1.xml":
            start = data.index(b'<c r="B14"')
            end = data.index(b'</c>', start) + 4
            data = data[:start] + """<c r="B14" s="14" t="str"><f>HYPERLINK("#'見積書'!C14","数量へ")</f><v>数量へ</v></c>""".encode() + data[end:]
        dst.writestr(path, data)
PY
    # The printed label should match a plain text cell with the same style.
    python3 - "$source_book" "$scratch/label.xlsx" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], "x") as dst:
    for path in src.namelist():
        data = src.read(path)
        if path == "xl/worksheets/wxele-sheet1.xml":
            start = data.index(b'<c r="B14"')
            end = data.index(b'</c>', start) + 4
            data = data[:start] + '<c r="B14" s="14" t="inlineStr"><is><t>数量へ</t></is></c>'.encode() + data[end:]
        dst.writestr(path, data)
PY
    "$binary" --render "$source_book" "$scratch/link.png" --print-layout
    "$binary" --render "$scratch/label.xlsx" "$scratch/label.png" --print-layout
    cmp "$scratch/link.png" "$scratch/label.png"
    cp "$source_book" "$book"
    duplicate_and_edit B14 4
    "$binary" --inspect "$book" > "$scratch/model.json"
    "$binary" --export-print "$book" "$scratch/print.pdf" | grep '^2 pages,'
    python3 - "$book" "$scratch/model.json" <<'PY'
import json, sys, xml.etree.ElementTree as ET, zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    root = ET.fromstring(z.read("xl/workbook.xml"))
names = root.findall(".//{*}definedName")
entries = {(int(n.get("localSheetId", "-1")), n.get("name")): n for n in names}
print({k:v.text for k,v in entries.items()})
assert len(names) == len(entries) == 7
assert entries[-1, "OriginalQuantity"].text == "'見積書'!$C$14"
sheets = json.load(open(sys.argv[2]))["content"]["Sheets"]
assert len(sheets) == 2
for i, title in enumerate(["見積書", "見積書 (2)"]):
    sheet = sheets[i]
    assert sheet["name"] == title
    link = sheet["cells"]["B14"]
    assert link["input"] == f"""=HYPERLINK("#'{title}'!C14","数量へ")""", link["input"]
    assert link["display"] == "数量へ", link
    assert sheet["cells"]["C14"]["value"] == ("4" if not i else "6")
    for key, ref, comment in [("_xlnm.Print_Area","$A$1:$F$29","Area"),
                              ("_xlnm.Print_Titles","$1:$3","表題"),
                              ("Quantity","$C$14",None)]:
        entry = entries[i,key]
        assert entry.text == f"'{title}'!{ref}", entry.text
        if comment:
            assert entry.get("hidden") == "1" and entry.get("comment") == comment
PY
    exit 0
fi
for ext in xlsx xls; do
    export XDG_STATE_HOME="$scratch/state-$ext"
    source_book="examples/見積書.$ext"
    book="$scratch/copy.$ext"
    cp "$source_book" "$book"
    duplicate_and_edit C14 4
    "$binary" --inspect "$book" >"$scratch/after.json"
    "$binary" --export-print "$book" "$scratch/$ext.pdf" | grep "^2 pages,"
    python3 - "$scratch/after.json" <<'CHECK'
import json, sys
sheets = json.load(open(sys.argv[1],encoding="utf-8"))["content"]["Sheets"]
assert len(sheets) == 2, [s["name"] for s in sheets]
old, new = sheets
assert new["name"] == old["name"] + " (2)"
a, b = old["cells"], new["cells"]
for key, before, after in [("C14","4","6"),("F14","60000","90000"),("C9","143000","176000")]:
    print(key, a[key]["value"], b[key]["value"])
    assert (a[key]["value"], b[key]["value"]) == (before, after)
assert new["print"]["range"] == "A1:F29"
assert new["print"]["paper"] == "A4"
assert old["print"] == new["print"]
for field in ("merges", "widths", "heights", "hidden_rows", "hidden_columns",
              "default_row_height", "default_column_width"):
    assert old[field] == new[field], field
assert a.keys() == b.keys()
for key in a:
    if key != "C14":
        assert a[key]["input"] == b[key]["input"], key
    assert a[key]["style"] == b[key]["style"], key
print("All cell styles, formulas, merges and print settings retained.")
CHECK
done
export XDG_STATE_HOME="$scratch/state-chart"
book="$scratch/monthly.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
with zipfile.ZipFile("examples/売上月報.xlsx") as src, zipfile.ZipFile(sys.argv[1],"w") as dest:
    for path in src.namelist():
        data = src.read(path)
        if path == "xl/workbook.xml":
            data = data.replace(b"<sheets>", b'<bookViews><workbookView activeTab="1"/></bookViews><sheets>')
        dest.writestr(path,data)
PY
source_book="$scratch/monthly-before.xlsx"
cp "$book" "$source_book"
duplicate_and_edit B2 10000
"$binary" --inspect "$book" >"$scratch/monthly.json"
python3 - "$scratch/monthly.json" "$book" <<'PY'
import json,sys,zipfile,xml.etree.ElementTree as ET
sheets=json.load(open(sys.argv[1]))["content"]["Sheets"]
print([s["name"] for s in sheets])
assert [s["name"] for s in sheets] == ["明細","月報","月報 (2)"]
assert [s["cells"]["B2"]["value"] for s in sheets[1:]] == ["10000","6"]
charts={}
with zipfile.ZipFile(sys.argv[2]) as archive:
    for path in archive.namelist():
        if path.startswith("xl/charts/") and path.endswith(".xml"):
            series=ET.fromstring(archive.read(path)).find(".//{*}ser")
            ref=series.find(".//{*}val//{*}f").text
            charts[ref]=float(series.find(".//{*}val//{*}v").text)
print(charts)
assert charts == {"'月報'!$B$2:$B$4":10000, "'月報 (2)'!$B$2:$B$4":6}
PY
export XDG_STATE_HOME="$scratch/state-table"
source_book="$scratch/tables.xlsx"
book="$scratch/tables-copy.xlsx"
python3 - "$source_book" <<'PY'
import re,sys,zipfile
source="research/compatibility-fixtures/apache-poi/ExcelPivotTableSample.xlsx"
with zipfile.ZipFile(source) as src, zipfile.ZipFile(sys.argv[1],"w") as dest:
    for path in src.namelist():
        data=src.read(path)
        # Reserve the first suffix with another table on the same worksheet.
        if path=="xl/tables/table1.xml":
            extra=data.replace(b'Tabelle1',b'Tabelle1_2').replace(b'E1:G4',b'A1:C4')
            extra=extra.replace(b'id="1"',b'id="3"',1)
            dest.writestr("xl/tables/table2.xml",re.sub(rb' xr3?:uid="[^"]*"',b'',extra))
        if path=="[Content_Types].xml":
            entry=re.search(rb'<Override PartName="/xl/tables/table1.xml"[^>]*/>',data)[0]
            data=data.replace(entry,entry+entry.replace(b'table1.xml',b'table2.xml'))
        if path=="xl/worksheets/_rels/sheet1.xml.rels":
            entry=re.search(rb'<Relationship Id="rId1"[^>]*/>',data)[0]
            data=data.replace(entry,entry+entry.replace(b'table1.xml',b'table2.xml').replace(b'rId1',b'rId2'))
        if path=="xl/workbook.xml":
            data=data.replace(b'activeTab="2"', b'activeTab="0"')
        if path=="xl/worksheets/sheet1.xml":
            data=data.replace(b'<tableParts count="1">',b'<tableParts count="2"><tablePart r:id="rId2"/>')
            row=data.index(b'</row>',data.index(b'<row r="2"'))
            data=data[:row]+b'<c r="I2"><f>SUM(Tabelle1[Field2])+SUM(Tabelle1_2[Field2])</f><v>72</v></c>'+data[row:]
        dest.writestr(path,data)
PY
cp "$source_book" "$book"
duplicate_and_edit F2 11
"$binary" --inspect "$book" >"$scratch/tables.json"
python3 - "$scratch/tables.json" "$book" <<'PY'
import json,sys,zipfile,xml.etree.ElementTree as ET
sheets=json.load(open(sys.argv[1]))["content"]["Sheets"]
assert len(sheets)==4,[s["name"] for s in sheets]
for i,first,second,total in [(0,"Tabelle1","Tabelle1_2","72"),(3,"Tabelle1_3","Tabelle1_2_2","67")]:
    cell=sheets[i]["cells"]["I2"]
    print(sheets[i]["name"],cell["input"],cell["value"])
    assert cell["input"]==f"=SUM({first}[Field2])+SUM({second}[Field2])" and cell["value"]==total
with zipfile.ZipFile(sys.argv[2]) as archive:
    tables=[ET.fromstring(archive.read(p)) for p in archive.namelist() if p.startswith("xl/tables/") and p.endswith(".xml")]
    assert len(tables)==len({t.get("id") for t in tables})==4
    names={"Tabelle1":"E1:G4","Tabelle1_2":"A1:C4","Tabelle1_3":"E1:G4","Tabelle1_2_2":"A1:C4"}
    assert {t.get("displayName") for t in tables}==set(names)
    for t in tables:
        assert t.get("ref")==t.find("{*}autoFilter").get("ref")==names[t.get("displayName")]
        assert t.find("{*}tableStyleInfo").get("name")=="TableStyleMedium2"
        if t.get("displayName") in ("Tabelle1_3","Tabelle1_2_2"):
            assert not any(key.endswith("}uid") for item in t.iter() for key in item.attrib)
    cache=ET.fromstring(archive.read("xl/pivotCache/pivotCacheDefinition2.xml"))
    assert cache.find(".//{*}worksheetSource").get("name")=="Tabelle1"
PY
ISOLATED
