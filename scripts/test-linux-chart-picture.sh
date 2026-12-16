#!/usr/bin/env bash
# Exercise both ribbons on a disposable display, workbook and document.
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH"
case ${2:-word} in
    word|word-replace) export REPORT="$scratch/report.docx"; cp examples/案内状.docx "$REPORT" ;;
    slides|slide-image|replace|replace-chart) export REPORT="$scratch/report.pptx"; cp examples/紹介.pptx "$REPORT" ;;
    *) exit 2 ;;
esac
cp examples/グラフ配置.xlsx "$scratch/chart.xlsx"
printf '%s\n' '#!/bin/sh' 'echo "$REPORT"' > "$scratch/zenity"
chmod +x "$scratch/zenity"
"$1" --open "$scratch/chart.xlsx" &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" || true; rm -rf -- "$scratch"' EXIT
w=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$w" windowsize --sync "$w" 1460 940
sleep 2
click(){ xdotool mousemove --window "$w" "$1" "$2" sleep .3 click 1 sleep .9; }
click 700 370
click 930 66
xdotool key ctrl+o
sleep 2
xdotool getwindowname "$w" | grep -F "${REPORT##*/}"
click 470 17
if [[ ${2:-word} == slide-image || ${2:-word} == replace-chart ]]; then
    cp examples/透過画像.png "$scratch/image.png"
    printf '%s\n' '#!/bin/sh' 'echo "${REPORT%/*}/image.png"' >"$scratch/zenity"
    click 486 76
    if [[ $2 == replace-chart ]]; then
        xdotool key ctrl+s sleep 1
        cp "$REPORT" "$scratch/before.pptx"
        click 1070 76
    fi
elif [[ $REPORT == *.pptx ]]; then
    click 560 76
    if [[ $2 == replace ]]; then
        xdotool key ctrl+s sleep 1
        cp "$REPORT" "$scratch/before.pptx"
        cp examples/透過画像.png "$scratch/image.png"
        printf '%s\n' '#!/bin/sh' 'echo "${REPORT%/*}/image.png"' >"$scratch/zenity"
        click 1000 76
    fi
else
    click 50 185
    xdotool key Home Right Right
    click 530 86
    xdotool type --delay 80 101.6
    if [[ ${2:-word} == word-replace ]]; then
        cp examples/透過画像.png "$scratch/image.png"
        printf '%s\n' '#!/bin/sh' 'echo "${REPORT%/*}/image.png"' >"$scratch/zenity"
        click 450 76
        click 1385 647
    else
        click 670 76
    fi
fi
xdotool key ctrl+s
sleep 1
"$1" --export-print "$REPORT" "$scratch/report.pdf"
python3 - "$REPORT" "$scratch/report.pdf" "${2:-word}" <<'PY'
import runpy, struct, sys, zipfile
from pathlib import Path
from xml.etree import ElementTree as ET
slides = sys.argv[1].endswith(".pptx")
with zipfile.ZipFile(sys.argv[1]) as doc:
    images = [n for n in doc.namelist() if "/media/wxele-picture-" in n]
    assert len(images) == 1, images
    png = doc.read(images[0])
    w, h = struct.unpack(">II", png[16:24])
    if sys.argv[3] in ("slide-image", "replace"):
        assert png == Path("examples/透過画像.png").read_bytes()
    else:
        assert w > 300 and h > 150, (w, h)
    if slides:
        root = ET.fromstring(doc.read("ppt/slides/wxele-slide1.xml"))
        pic, = root.findall(".//{*}pic")
        extent = pic.find("{*}spPr/{*}xfrm/{*}ext")
        if sys.argv[3].startswith("replace"):
            with zipfile.ZipFile(Path(sys.argv[1]).with_name("before.pptx")) as before:
                previous = ET.fromstring(before.read("ppt/slides/wxele-slide1.xml")).find(".//{*}pic")
                for path in ("{*}spPr", "{*}nvPicPr"):
                    assert ET.tostring(previous.find(path)) == ET.tostring(pic.find(path))
        else:
            assert abs(int(extent.get("cx")) / int(extent.get("cy")) - w / h) < .001
        assert not ET.fromstring(doc.read("ppt/slides/wxele-slide2.xml")).findall(".//{*}pic")
        with zipfile.ZipFile("examples/紹介.pptx") as original:
            for i in (1, 2):
                def texts(package):
                    part = ET.fromstring(package.read(f"ppt/slides/wxele-slide{i}.xml"))
                    return [t.text for t in part.findall(".//{*}t")]
                assert texts(original) == texts(doc)
    else:
        root = ET.fromstring(doc.read("word/document.xml"))
        extent, = root.findall(".//{*}inline/{*}extent")
        expected = min(288, 180 * w / h) if sys.argv[3] == "word-replace" else 288
        assert abs(int(extent.get("cx")) / 12700 - expected) < .001, extent.attrib
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
ops = list(commands(Path(sys.argv[2])))
i, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
if not slides:
    assert abs(float(ops[i-1].split()[0]) - expected) < .01
assert f"/Width {w} ".encode() in ops[i][1] and f"/Height {h} ".encode() in ops[i][1]
print(f"Verified embedded {w} x {h} picture in {Path(sys.argv[1]).suffix} and PDF")
PY
ISOLATED
