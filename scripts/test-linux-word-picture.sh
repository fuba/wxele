#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" IMAGE_PATH="$scratch/image.png"
cp examples/透過画像.png "$IMAGE_PATH"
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
move 530 86
xdotool click 1
xdotool type --delay 80 25.4
move 450 71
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
# Drag the right edge in the page layout and check the saved print result.
python3 - "$window" <<'PY'
import ctypes as c, sys
x = c.CDLL("libX11.so.6")
x.XOpenDisplay.restype = x.XGetImage.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
sample = c.c_void_p(x.XGetImage(display, int(sys.argv[1]), 276, 334, 1, 1, -1, 2))
assert sample.value
pixel = x.XGetPixel(sample, 0, 0) & 0xffffff
assert pixel == 0x1667bc, f"Drag handle hidden: {pixel:06x}"
PY
move 276 334
xdotool mousedown 1
move 347 334
xdotool mouseup 1
sleep 0.7
xdotool key ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/dragged.pdf"
python3 - "$scratch/dragged.pdf" <<'PY'
import sys, runpy
from pathlib import Path
ops = list(runpy.run_path("scripts/compare-business-prints.py")["commands"](Path(sys.argv[1])))
i, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
w, _, _, h = map(float, ops[i-1].split()[:4])
assert abs(w - 108) < 1 and abs(h - w * 0.625) < 0.02, (w,h)
print("Inline picture drag verified", w, h)
PY
# Reopen the panel at the paragraph, resize, remove, then undo.
move 50 185
xdotool click 1
move 615 72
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
move 615 72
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
    assert all(abs(float(a)-b) < 0.001 for a, b in zip(matrix[:4], [144, 0, 0, 90], strict=True)), (name, matrix)
with zipfile.ZipFile(root / "removed.docx") as z:
    assert b"wp:inline" not in z.read("word/document.xml")
    assert "word/media/wxele-picture-1.png" not in z.namelist()
    assert b"wxele-picture-1.png" not in z.read("word/_rels/document.xml.rels")
    assert b"wxele-picture-1.png" not in z.read("[Content_Types].xml")
print("DOCX picture sidebar: resize, remove and undo verified.")
PY
if [[ -n ${WXELE_WORKFLOW_COPY:-} ]]; then
    (set -C; cat "$book" >"$WXELE_WORKFLOW_COPY")
fi
# Replace a landscape image with a portrait without moving the surrounding text.
python3 - "$IMAGE_PATH" <<'PY'
import struct, sys, zlib
def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
with open(sys.argv[1], "wb") as f:
    f.write(b"\x89PNG\r\n\x1a\n")
    f.write(chunk(b"IHDR", struct.pack(">2I5B", 20, 40, 8, 2, 0, 0, 0)))
    f.write(chunk(b"IDAT", zlib.compress((b"\0" + b"\x12\x56\x78" * 20) * 40)))
    f.write(chunk(b"IEND", b""))
PY
move 50 185
xdotool click 1
move 615 72
xdotool click 1
sleep 0.6
move 1280 618
xdotool click 1
sleep 0.8
xdotool key ctrl+s
sleep 1
"$1" --export-print "$book" "$scratch/replaced.pdf"
python3 - "$book" "$scratch/replaced.pdf" "$IMAGE_PATH" <<'PY'
import sys, runpy, zipfile
from pathlib import Path
from xml.etree import ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as z:
    assert "word/media/wxele-picture-1.png" not in z.namelist(), z.namelist()
    assert z.read("word/media/wxele-picture-2.png") == Path(sys.argv[3]).read_bytes()
    para = ET.fromstring(z.read("word/document.xml")).findall(".//{*}body/{*}p")[1]
    parts = ["@" if node.tag.endswith("}drawing") else node.text or ""
             for node in para.iter() if node.tag.endswith(("}drawing", "}t"))]
    assert "".join(parts) == "お取@引先各位", parts
ops = list(runpy.run_path("scripts/compare-business-prints.py")["commands"](Path(sys.argv[2])))
i, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
matrix = ops[i-1].split()
assert all(abs(float(a)-b) < 0.001 for a, b in zip(matrix[:4], [45, 0, 0, 90], strict=True)), matrix
print("Inline picture replacement verified in DOCX and PDF.")
PY
move 50 185
xdotool click 1
move 615 72
xdotool click 1
sleep 0.6
move 1280 666
xdotool click 1
xdotool type --delay 60 Figure1
move 1290 787
xdotool click 1
xdotool type --delay 60 PortraitAlt
xdotool key Return
sleep 0.7
# Applying metadata should preserve the pending caption.
move 1280 666
xdotool click 1
xdotool key Return
sleep 0.7
xdotool key ctrl+s
sleep 1
python3 - "$book" "$scratch" "$1" <<'PY'
from pathlib import Path
from xml.etree import ElementTree as ET
import sys, zipfile, runpy, subprocess
book, scratch, app = map(Path, sys.argv[1:])
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
with zipfile.ZipFile(book) as z:
    parts = {name:z.read(name) for name in z.namelist()}
w = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
root = ET.fromstring(parts["word/document.xml"])
first, photo, caption = root.findall(".//{*}body/{*}p")[:3]
assert photo.find(".//{*}drawing") is not None
assert photo.find(".//{*}docPr").get("descr") == "PortraitAlt"
assert photo.find("./{*}pPr/{*}keepNext") is not None
assert caption.find("./{*}pPr/{*}jc").get(w+"val") == "center"
assert "".join(caption.itertext()).strip() == "Figure1"
def placement(path):
    pdf = path.with_suffix(".pdf")
    subprocess.run([app,"--export-print",path,pdf],check=True,stdout=subprocess.DEVNULL)
    result = pages(pdf)
    assert "PortraitAlt" not in "".join(op for page in result for op in page if isinstance(op,str))
    image, = [i for i,ops in enumerate(result)
              if any(isinstance(o,tuple) and o[0]=="picture" for o in ops)]
    label, = [i for i,ops in enumerate(result)
              if "Figure1" in "".join(o for o in ops if isinstance(o,str))]
    return image,label
assert placement(book) == (0,0)
# Leave room for the picture alone, then compare with keepNext disabled.
ET.register_namespace("w",w[1:-1])
ET.register_namespace("r","http://schemas.openxmlformats.org/officeDocument/2006/relationships")
def probe(enabled, space):
    first.find("./{*}pPr/{*}spacing").set(w+"after",str(space))
    photo.find("./{*}pPr/{*}keepNext").set(w+"val",str(enabled))
    path = scratch/"boundary.docx"
    with zipfile.ZipFile(path,"w") as z:
        for name,data in parts.items():
            z.writestr(name, ET.tostring(root) if name=="word/document.xml" else data)
    return placement(path)
for space in range(13200,11999,-100):
    if probe(0,space)==(0,1):
        assert probe(1,space)==(1,1)
        print("DOCX caption verified with page-boundary control at",space,"twips")
        break
else:
    raise AssertionError("No isolated caption in control document")
PY
ISOLATED
