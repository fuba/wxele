#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
source scripts/linux-save-check.sh
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
book="$scratch/search.pptx"
python3 - "$book" <<'PY'
import sys,zipfile
with zipfile.ZipFile("examples/紹介.pptx") as src, zipfile.ZipFile(sys.argv[1],"w") as dst:
    for item in src.namelist():
        data=src.read(item)
        if item=="ppt/slides/wxele-slide1.xml":
            data=data.decode().replace("Wxele","Ａ１　ｶﾞｲﾄﾞ").replace("Rust", "A1 ガイド").encode()
        elif item=="ppt/slides/wxele-slide2.xml":
            data=data.decode().replace("最初のステップ","Ａ１ ガイド①").encode()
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
field 340 'A1 ガイド'
click 518
click 477
save_changed_workbook "$book"
python3 - "$book" <<'PY'
import sys,zipfile,xml.etree.ElementTree as ET
def styles(root):
    return [ET.tostring(r, encoding="unicode").strip() for r in root.findall(".//{*}rPr")]

with zipfile.ZipFile(sys.argv[1]) as z, zipfile.ZipFile("examples/紹介.pptx") as original:
    for n,expected in [(1,"A1 ガイド"), (2,"A1 ガイド①")]:
        root=ET.fromstring(z.read(f"ppt/slides/wxele-slide{n}.xml"))
        before=ET.fromstring(original.read(f"ppt/slides/wxele-slide{n}.xml"))
        assert styles(before) and styles(root)==styles(before), n
        texts=[t.text for t in root.findall(".//{*}t")]
        print(texts)
        assert texts[0]==expected
        if n==1:
            assert texts[1]=="A1 ガイド で作る Office ワークスペース"
            assert texts[2]=="日本語 / 中文 / 한국어 / Tiếng Việt"
PY
ISOLATED
