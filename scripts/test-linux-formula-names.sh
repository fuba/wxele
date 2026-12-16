#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
app=
trap 'if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" || true; fi; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/saved-result.xlsx"
python3 - "$book" <<'PY'
import sys, zipfile
s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
rels = "http://schemas.openxmlformats.org/package/2006/relationships"
with zipfile.ZipFile(sys.argv[1], 'x', zipfile.ZIP_DEFLATED) as z:
    z.writestr('[Content_Types].xml', '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
    <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
    <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>''')
    z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
    z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
    z.writestr('xl/workbook.xml', f'''<workbook xmlns="{s}" xmlns:r="{r}">
        <sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets>
        <definedNames>
          <definedName name="合計">帳票!$A$3</definedName>
          <definedName name="税率１" localSheetId="0" hidden="1">帳票!$B$3</definedName>
          <definedName name="税率1">帳票!$C$3</definedName>
        </definedNames></workbook>''')
    z.writestr('xl/worksheets/sheet1.xml', f'''<worksheet xmlns="{s}"><sheetData>
        <row r="3"><c r="A3"><v>100</v></c><c r="B3"><v>8</v></c><c r="C3"><v>10</v></c></row>
        </sheetData></worksheet>''')
PY
"$1" --open "$book" --ribbon データ &
app=$!
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 960 600
sleep 1
paste() {
    printf '%s' "$1" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep .2
    xdotool key ctrl+v
    sleep .5
}
xdotool key --delay 150 ctrl+Home F2
paste '=合計'
xdotool key --delay 180 Tab F2
paste '＝ＳＵＭ（Ａ１、税率１）'
xdotool mousemove --window "$window" 905 111 sleep .3 click 1 sleep .6
xdotool key --delay 180 Return ctrl+s
sleep 1
"$1" --inspect "$book" > "$scratch/result"
python3 - "$scratch/result" <<'PY'
import json, sys
cells = json.load(open(sys.argv[1]))["content"]["Sheets"][0]["cells"]
for key in ("A1", "B1"):
    print(key, cells[key]["input"], cells[key]["value"])
assert cells["A1"]["input"] == "=合計" and cells["A1"]["value"] == "100"
assert cells["B1"]["input"] == "=SUM(A1,税率１)" and cells["B1"]["value"] == "108"
PY
ISOLATED
