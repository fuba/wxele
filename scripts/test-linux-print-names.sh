#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
app=
trap 'if [[ -n $app ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/sales.xlsx"
python3 -B - "$book" <<'PY'
import sys, zipfile
names = """<definedNames>
<definedName name="_xlnm.Print_Titles" localSheetId="0" hidden="1" comment="各ページの見出し">'売上集計'!$1:$1</definedName>
<definedName name="UnitPrice" localSheetId="0">'売上集計'!$C$2</definedName>
<definedName name="_xlnm.Print_Area" localSheetId="0" hidden="1" comment="明細と合計">'売上集計'!$A$1:$D$5</definedName>
</definedNames>"""
with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(sys.argv[1], "x") as out:
    for name in src.namelist():
        data = src.read(name)
        if name == "xl/workbook.xml":
            data = data.replace(b"</sheets>", b"</sheets>" + names.encode())
        out.writestr(name, data)
PY
"$1" --open "$book" &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
sleep 1
xdotool key --delay 200 ctrl+Home Right Down 4 Return
sleep .6
save_changed_workbook "$book"
"$1" --inspect "$book" > "$scratch/model.json"
"$1" --portable-fonts --export-print "$book" "$scratch/sales.pdf" --locale ja-JP
python3 -B - "$scratch" <<'PY'
import json, pathlib, sys, zipfile, xml.etree.ElementTree as ET
root = pathlib.Path(sys.argv[1])
cells = json.loads((root / "model.json").read_text())["content"]["Sheets"][0]["cells"]
assert cells["B2"]["input"] == "4" and cells["D5"]["value"] == "13800"
with zipfile.ZipFile(root / "sales.xlsx") as book:
    names = ET.fromstring(book.read("xl/workbook.xml")).findall(".//{*}definedName")
entries = [(n.get("name"), n.get("localSheetId"), n.get("hidden"), n.get("comment"), n.text) for n in names]
print(entries)
assert entries == [
    ("_xlnm.Print_Titles", "0", "1", "各ページの見出し", "'売上集計'!$1:$1"),
    ("UnitPrice", "0", None, None, "'売上集計'!$C$2"),
    ("_xlnm.Print_Area", "0", "1", "明細と合計", "'売上集計'!$A$1:$D$5"),
]
PY
ISOLATED
