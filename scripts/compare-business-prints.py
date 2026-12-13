"""Compare the five single-page PDFs produced by verify-package-smoke.ps1.

Only the Wxele writer's text and vector commands are supported. Font subset
numbers can differ by platform, so compare mapped Unicode and font size.
This is not a visual comparison of glyph outlines.
"""
import argparse
import re
import zlib
from pathlib import Path

SAMPLES = ("見積書.xlsx", "見積書.xls", "請求書.xlsx", "案内状.docx", "案内状.doc")


def stream(obj):
    header, data = obj.split(b"stream\n", 1)
    size = int(re.search(rb"/Length (\d+)", header)[1])
    data = data[:size]
    return zlib.decompress(data) if b"/FlateDecode" in header else data


def cid_bytes(literal):
    if literal.startswith(b"<"):
        return bytes.fromhex(literal[1:-1].decode())
    if not literal.startswith(b"(") or not literal.endswith(b")"):
        raise ValueError("Unexpected glyph operand")
    escapes = {ord(a): ord(b) for a, b in zip("nrtbf", "\n\r\t\b\f")}

    def unescape(match):
        code = match[1]
        if 48 <= code[0] <= 55:
            return bytes([int(code, 8)])
        return bytes([escapes.get(code[0], code[0])])

    return re.sub(rb"\\([0-7]{1,3}|.)", unescape, literal[1:-1])


def commands(path):
    pdf = path.read_bytes()
    objects = dict(re.findall(rb"(?ms)^(\d+) 0 obj\n(.*?)\nendobj", pdf))
    page, = (v for v in objects.values() if b"/Type /Page\n" in v)
    yield re.search(rb"/MediaBox \[([^]]+)\]", page)[1]
    fonts = {}
    for name, ref in re.findall(rb"/(F\d+) (\d+) 0 R", page):
        cmap = stream(objects[re.search(rb"/ToUnicode (\d+) 0 R", objects[ref])[1]])
        fonts[name] = {}
        for block in re.findall(rb"(?s)beginbfchar(.*?)endbfchar", cmap):
            for key, value in re.findall(rb"<(\w+)> <(\w+)>", block):
                fonts[name][bytes.fromhex(key.decode())] = bytes.fromhex(value.decode()).decode("utf-16-be")
    content = stream(objects[re.search(rb"/Contents (\d+) 0 R", page)[1]])
    font = None
    for line in content.split(b"\n"):
        if line.endswith(b" Tf"):
            name, size, _ = line.split()
            font = fonts[name[1:]]
            yield size + b" Tf"
        elif line.endswith(b" Tj"):
            data = cid_bytes(line[:-3])
            if not font or not data or len(data) % 2:
                raise ValueError(f"Unsupported font encoding in {path}")
            yield "".join(font[data[i:i+2]] for i in range(0, len(data), 2))
        elif line.endswith(b" gs"):
            ref = re.search(re.escape(line[:-3]) + rb" (\d+) 0 R", page)[1]
            yield objects[ref]
        elif line.endswith((b" TJ", b" Do", b" sh")):
            raise ValueError(f"Unsupported drawing command in {path}")
        else:
            yield line


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    args = parser.parse_args()
    for name in SAMPLES:
        a, b = (list(commands(root / (name + ".pdf"))) for root in (args.first, args.second))
        if a != b:
            index = next((n for n, pair in enumerate(zip(a, b)) if pair[0] != pair[1]), min(len(a),len(b)))
            raise SystemExit(f"{name}: command {index} differs: {a[index:index+1]} vs {b[index:index+1]}")
        count = sum(len(item) for item in a if isinstance(item, str))
        if not count:
            raise SystemExit(f"{name}: no text")
        print(f"{name}: {count} Unicode characters, matching print commands")


if __name__ == "__main__":
    main()
