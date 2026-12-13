"""Compare business PDFs and optional six-format samples from verify-package-smoke.ps1.

Supports Wxele text, vector commands and Type 3 raster glyphs. Font subset
numbers can differ by platform, so compare mapped Unicode and font size.
Vector glyph outlines and printer output require separate visual checks.
"""
import argparse
import hashlib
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
    tree, = (v for v in objects.values() if b"/Type /Pages\n" in v)
    refs = re.findall(rb"(\d+) 0 R", re.search(rb"/Kids \[([^]]+)\]", tree)[1])
    if not refs or len(refs) != int(re.search(rb"/Count (\d+)", tree)[1]):
        raise ValueError(f"Unsupported page tree in {path}")
    for index, ref in enumerate(refs):
        yield ("page", index)
        yield from page_commands(objects, objects[ref], path)


def raster_glyph(objects, font, code):
    glyph = re.search(rb"/g%d (\d+) 0 R" % code, font)[1]
    drawing = stream(objects[glyph])
    image = re.search(rb"/Image(\d+) Do", drawing)
    if image is None:
        return ("glyph", drawing)
    resource = re.search(rb"/Image" + image[1] + rb" (\d+) 0 R", font)
    obj = objects[resource[1]]
    mask = re.search(rb"/SMask (\d+) 0 R", obj.split(b"stream\n", 1)[0])
    pixels = hashlib.sha256(stream(obj)).hexdigest()
    alpha = hashlib.sha256(stream(objects[mask[1]])).hexdigest() if mask else None
    size = re.search(rb"/Width (\d+)\s+/Height (\d+)", obj).groups()
    return ("glyph", drawing.replace(image[0], b"/Image Do"), size, pixels, alpha)


def page_commands(objects, page, path):
    yield re.search(rb"/MediaBox \[([^]]+)\]", page)[1]
    fonts = {}
    raster = {}
    for name, ref in re.findall(rb"/((?:F|RasterText)\d+) (\d+) 0 R", page):
        cmap = stream(objects[re.search(rb"/ToUnicode (\d+) 0 R", objects[ref])[1]])
        fonts[name] = {}
        if name.startswith(b"RasterText"):
            raster[name] = objects[ref]
        for block in re.findall(rb"(?s)beginbfchar(.*?)endbfchar", cmap):
            for key, value in re.findall(rb"<(\w+)> <(\w+)>", block):
                fonts[name][bytes.fromhex(key.decode())] = bytes.fromhex(value.decode()).decode("utf-16-be")
    content = stream(objects[re.search(rb"/Contents (\d+) 0 R", page)[1]])
    font = None
    for line in content.split(b"\n"):
        if line.endswith(b" Tf"):
            name, size, _ = line.split()
            font = fonts[name[1:]]
            width = 1 if name.startswith(b"/RasterText") else 2
            yield size + b" Tf"
        elif line.endswith(b" Tj"):
            data = cid_bytes(line[:-3])
            if not font or not data or len(data) % width:
                raise ValueError(f"Unsupported font encoding in {path}")
            if width == 1:
                for code in data:
                    yield raster_glyph(objects, raster[name[1:]], code)
            yield "".join(font[data[i:i+width]] for i in range(0, len(data), width))
        elif line.endswith(b" gs"):
            ref = re.search(re.escape(line[:-3]) + rb" (\d+) 0 R", page)[1]
            yield objects[ref]
        elif line.endswith((b" TJ", b" Do", b" sh")):
            raise ValueError(f"Unsupported drawing command in {path}")
        else:
            yield line


def check_monthly_sales(commands):
    pages = []
    for item in commands:
        if isinstance(item, tuple) and item[0] == "page":
            pages.append([])
        elif isinstance(item, str):
            pages[-1].append(item)
    if len(pages) != 3:
        raise ValueError("Expected two daily ledgers and one monthly summary")
    for index, chunks in enumerate(pages[:2]):
        text = "".join(chunks)
        dates = re.findall(r"2026/04/(\d\d)", text)
        expected = [f"{day:02}" for day in range(1 + index * 15, 16 + index * 15)]
        if dates != expected or "日付数量単価金額" not in text or "#" in text:
            raise ValueError(f"Daily ledger page {index + 1} has incorrect dates, headers or overflow")
    summary = "".join(pages[2])
    for label in ("上旬10,00010", "中旬10,00010", "下旬10,00010", "月合計30,00030", "旬別売上"):
        if label not in summary:
            raise ValueError(f"Monthly summary missing {label}")


def check_fit_workbook(name, items):
    pages = []
    for index, item in enumerate(items):
        if isinstance(item, tuple) and item[0] == "page":
            _, _, width, height = map(float, items[index + 1].split())
            if (width > height) != (name != "fit-actual.xlsx"):
                raise ValueError(f"{name}: incorrect page orientation on page {item[1]+1}")
            pages.append([])
        elif isinstance(item, str):
            pages[-1].append(item)
    if (len(pages) == 1) != (name == "fit-one.xlsx"):
        raise ValueError(f"{name}: unexpected page count {len(pages)}")
    headers = [int(label) for page in pages for label in re.findall(r"項目(\d+)", "".join(page))]
    if headers != list(range(1, 11)):
        raise ValueError(f"{name}: incorrect column headers")
    records = [re.findall(r"R(\d{3})C(\d{2})", "".join(page)) for page in pages]
    expected = [(f"{row:03}", f"{col:02}") for row in range(1, 131) for col in range(1, 11)]
    if sorted(cell for page in records for cell in page) != expected:
        raise ValueError(f"{name}: missing or duplicated records")
    if name == "fit-wide.xlsx" and any(len({col for _, col in page}) != 10 for page in records):
        raise ValueError(f"{name}: all ten columns must appear on each page")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    parser.add_argument("--six-formats", action="store_true")
    parser.add_argument("--report", action="store_true")
    parser.add_argument("--monthly-sales", action="store_true")
    parser.add_argument("--fit-workbooks", action="store_true")
    parser.add_argument("--previews", action="store_true", help="Compare all -PrintPreviews PNGs byte for byte")
    args = parser.parse_args()
    extra = ("xlsx", "xls", "docx", "doc", "pptx", "ppt") if args.six_formats else ()
    failures = []
    if args.report:
        extra += ("月次報告書.docx",)
    if args.monthly_sales:
        extra += ("売上月報.xlsx",)
    if args.fit_workbooks:
        extra += ("fit-wide.xlsx", "fit-one.xlsx", "fit-actual.xlsx")
    for name in SAMPLES + extra:
        a, b = (list(commands(root / (name + ".pdf"))) for root in (args.first, args.second))
        if a != b:
            index = next((n for n, pair in enumerate(zip(a, b)) if pair[0] != pair[1]), min(len(a),len(b)))
            failures.append(f"{name}: command {index} differs: {a[index:index+1]} vs {b[index:index+1]}")
            continue
        if name == "売上月報.xlsx":
            check_monthly_sales(a)
        if name.startswith("fit-"):
            check_fit_workbook(name, a)
        count = sum(len(item) for item in a if isinstance(item, str))
        if not count:
            raise SystemExit(f"{name}: no text")
        print(f"{name}: {count} Unicode characters, matching print commands")
        if args.previews:
            pages = sum(isinstance(item, tuple) and item[0] == "page" for item in a)
            for page in range(1, pages + 1):
                filename = f"{name}.page-{page}.png"
                images = [(root / filename).read_bytes() for root in (args.first, args.second)]
                if not images[0].startswith(b"\x89PNG\r\n\x1a\n") or images[0] != images[1]:
                    failures.append(f"{filename}: preview PNG differs or is invalid")
                else:
                    print(f"{filename}: identical print preview PNG")
    if failures:
        raise SystemExit("\n".join(failures))

if __name__ == "__main__":
    main()
