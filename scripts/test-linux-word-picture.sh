#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" IMAGE_PATH="$PWD/examples/透過画像.png"
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
echo "$IMAGE_PATH"
PICKER
chmod +x "$scratch/zenity"
book="$scratch/test.docx"
cp examples/案内状.docx "$book"
"$1" --open "$book" --ribbon 挿入 &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 1460 940
sleep 1
move() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
}
move 50 185
xdotool click 1
xdotool key Home Right Right
move 460 86
xdotool click 1
xdotool type --delay 80 25.4
move 385 71
xdotool click 1
sleep 1
xdotool key ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/test.pdf"
python3 - "$book" "$scratch/test.pdf" <<'PY'
import sys,runpy,zipfile
from pathlib import Path
with zipfile.ZipFile(sys.argv[1]) as z:
    from xml.etree import ElementTree as ET
    assert z.read("word/media/wxele-picture-1.png") == Path("examples/透過画像.png").read_bytes()
    root = ET.fromstring(z.read("word/document.xml"))
    para = root.findall(".//{*}body/{*}p")[1]
    parts = ["@" if node.tag.endswith("}drawing") else node.text or ""
             for node in para.iter() if node.tag.endswith(("}drawing", "}t"))]
    assert "".join(parts) == "お取@引先各位", parts
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
ops = list(commands(Path(sys.argv[2])))
i, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
assert ops[i][3] is not None
matrix = ops[i-1].split()
assert matrix[-1] == b"cm" and list(map(float, matrix[:4])) == [72, 0, 0, 45], matrix
print("DOCX inline picture: Japanese cursor position, transparency and 25.4 mm PDF width verified.")
PY
# Reopen the panel at the paragraph, resize, remove, then undo.
move 50 185
xdotool click 1
move 540 72
xdotool click 1
sleep 0.6
move 1280 532
xdotool click 1
xdotool key ctrl+a
xdotool type --delay 80 50.8
move 1380 532
xdotool click 1
sleep 0.6
xdotool key ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/wide.pdf"
move 50 185
xdotool click 1
move 540 72
xdotool click 1
sleep 0.6
move 1275 575
xdotool click 1
sleep 0.6
xdotool key ctrl+s
sleep 1
cp "$book" "$scratch/removed.docx"
xdotool key ctrl+z
sleep 0.6
xdotool key ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/restored.pdf"
python3 - "$scratch" <<'PY'
from pathlib import Path
import sys, runpy, zipfile
root = Path(sys.argv[1])
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
for name in ["wide", "restored"]:
    ops = list(commands(root / (name + ".pdf")))
    i, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
    matrix = ops[i-1].split()
    assert list(map(float, matrix[:4])) == [144, 0, 0, 90], (name, matrix)
with zipfile.ZipFile(root / "removed.docx") as z:
    assert b"wp:inline" not in z.read("word/document.xml")
    assert "word/media/wxele-picture-1.png" not in z.namelist()
    assert b"wxele-picture-1.png" not in z.read("word/_rels/document.xml.rels")
    assert b"wxele-picture-1.png" not in z.read("[Content_Types].xml")
print("DOCX picture sidebar: resize, remove and undo verified.")
PY
ISOLATED
