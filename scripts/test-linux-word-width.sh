#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/search.docx"
python3 - "$book" <<'PY'
import sys,zipfile
with zipfile.ZipFile("examples/案内状.docx") as src, zipfile.ZipFile(sys.argv[1],"w") as dst:
    for item in src.namelist():
        data=src.read(item)
        if item=="word/document.xml":
            data="""<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:body><w:p><w:r><w:t>①👩‍💻</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>Ａ１　ｶﾞｲﾄﾞ</w:t></w:r>
<w:r><w:t>／A1 ガイド㍿</w:t></w:r></w:p></w:body></w:document>""".encode()
        dst.writestr(item,data)
PY
"$1" --open "$book" --ribbon 検索と置換 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
click() {
    xdotool mousemove --window "$window" "$1" 86 sleep .25 click 1 sleep .4
}
field() {
    click "$1"
    printf %s "$2" | xclip -selection clipboard -i
    xdotool key --delay 150 ctrl+a ctrl+v
    sleep .4
}
field 90 'A1 ガイド'
field 340 '案内'
click 704
click 568
save_changed_workbook "$book"
python3 - "$book" <<'PY'
import sys,zipfile,xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    root=ET.fromstring(z.read("word/document.xml"))
text="".join(t.text or "" for t in root.findall(".//{*}t"))
print(text)
assert text=="①👩‍💻案内／案内㍿",text
assert any(r.find("{*}rPr/{*}b") is not None and r.findtext("{*}t")=="案内"
           for r in root.findall(".//{*}r"))
PY
ISOLATED
