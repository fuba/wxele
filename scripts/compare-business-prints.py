"""Compare business PDFs and optional six-format samples from verify-package-smoke.ps1.

Supports Wxele text, vector commands and Type 3 raster glyphs. Font subset
numbers can differ by platform, so compare mapped Unicode and font size.
Vector glyph outlines and printer output require separate visual checks.
"""
import argparse
import hashlib
import json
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


def picture_data(objects, ref, *, mask=False):
    obj = objects[ref]
    header = obj.split(b"stream\n", 1)[0]
    if b"/Subtype /Image" not in header:
        raise ValueError("Expected a bitmap XObject")
    alpha = None
    ref_mask = re.search(rb"/SMask (\d+) 0 R", header)
    if ref_mask:
        if mask:
            raise ValueError("Nested soft mask")
        alpha = picture_data(objects, ref_mask[1], mask=True)
        header = header.replace(ref_mask[0], b"/SMask")
    # Compare decoded bytes, including alpha, independent of compression and IDs.
    header = re.sub(rb"/Length \d+|/Filter /FlateDecode", b"", header)
    return ("picture", b" ".join(header.split()), hashlib.sha256(stream(obj)).digest(), alpha)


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
        elif re.fullmatch(rb"/Image\d+ Do", line):
            ref = re.search(re.escape(line[:-3]) + rb" (\d+) 0 R", page)[1]
            yield picture_data(objects, ref)
        elif line.endswith((b" TJ", b" Do", b" sh")):
            raise ValueError(f"Unsupported drawing command in {path}")
        else:
            yield line


def has_ime_edit(ext, items):
    """Locate the edited field in the six fixed examples, not the sender's address."""
    text = "".join(item for item in items if isinstance(item, str))
    if ext in ("xlsx", "xls"):
        return "東京発行日" in text
    if ext in ("docx", "doc"):
        return "東京青葉デザイン株式会社" in text
    return ext in ("pptx", "ppt") and text.startswith("東京")


def check_monthly_sales(commands, edited=False):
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
    first, total = ("上旬13,20013", "月合計33,20033") if edited else ("上旬10,00010", "月合計30,00030")
    for label in (first, "中旬10,00010", "下旬10,00010", total, "旬別売上"):
        if label not in summary:
            raise ValueError(f"Monthly summary missing {label}")


EDITED = {
    "edited-estimate.xlsx": ("¥156,200", "5頁14,40072,000", "合計（税込）156,200"),
    "edited-legacy.xls": ("¥176,000", "6頁15,00090,000", "合計（税込）176,000"),
    "edited-roster.xlsx": ("青木あおきあおき上海", "佐藤さとうさとうViệt🦀", "山田やまだやまだ서울"),
    "edited-summary.xlsx": ("鉛筆3120360", "定規2250500", "860"),
    "edited-monthly.xlsx": (),
}


def check_edited_picture(name, first, second, ops):
    a, b = (json.loads((root / (name + ".json")).read_text(encoding="utf-8"))
            for root in (first, second))
    if len(a["source_sha256"]) != 32 or a["source_sha256"] != b["source_sha256"]:
        raise ValueError(f"{name}: different source documents")
    paragraphs = a["content"]["Text"]
    if paragraphs != b["content"]["Text"] or paragraphs[1]["text"] != "お取引先各位":
        raise ValueError(f"{name}: unexpected paragraph content")
    index, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
    matrix = ops[index-1].split()
    if ops[index][3] is None or matrix[-1] != b"cm" or len(matrix) != 7:
        raise ValueError(f"{name}: missing transparency or transform")
    if not all(abs(float(v)-expected) < 0.001 for v, expected in zip(matrix, [144, 0, 0, 90])):
        raise ValueError(f"{name}: unexpected image dimensions {matrix}")
    text = lambda part: "".join(op for op in part if isinstance(op, str)).replace(" ", "")
    if not text(ops[:index]).endswith("お取") or not text(ops[index+1:]).startswith("引先各位"):
        raise ValueError(f"{name}: incorrect picture position")


def compare_workbook(name, first, second):
    # The full inspection includes host paths and file timestamps. Compare
    # independently loaded sheet data and the byte identity of the inputs.
    a, b = (json.loads((root / (name + ".json")).read_text(encoding="utf-8"))
            for root in (first, second))
    if len(a["source_sha256"]) != 32 or a["source_sha256"] != b["source_sha256"]:
        raise ValueError(f"{name}: different source workbooks")
    sheets, other = a["content"]["Sheets"], b["content"]["Sheets"]
    if not sheets or len(sheets) != len(other):
        raise ValueError(f"{name}: worksheet count mismatch")
    for left, right in zip(sheets, other):
        for key in ("name", "cells", "widths", "heights", "merges", "print",
                    "pictures", "charts", "hidden_rows", "hidden_columns"):
            if left[key] != right[key]:
                raise ValueError(f"{name}: {left['name']} {key} differ")
    print(f"{name}: matching source hash and worksheet data")


def selection_pages(source, scale):
    """Expected cell order on every page, independent of the renderer."""
    actual = scale in ("sheet", "actual", "titles")
    if source == "selection.xls":
        rows = [[f"項目{column}" for column in range(1, 11)]]
        rows += [[f"R{row:03}C{column:02}" for column in range(1, 11)]
                 for row in range(1, 131)]
        widths = (0, 8, 10) if actual else (0, 10)
        breaks = (0, 38, 76, 114, 131) if actual else (0, 47, 94, 131)
    else:
        rows = [["品目", "", "総額"], ["😀鉛筆えんぴつ", "3", "360"]]
        rows += [[f"明細{row:03}", "1", str(row)] for row in range(3, 103)]
        rows[4:6] = [["東京支店", "3", "015"], ["大阪支店", "4", "024"]]
        widths = (0, 2, 3) if actual else (0, 3)
        breaks = (0, 36, 81, 102) if actual else (0, 37, 83, 102)
    if scale == "titles":
        # Each continuation loses one detail row to the heading. Both
        # horizontal bands fit with the first column repeated on the second.
        breaks = (0, 38, 75, 112, 131) if source == "selection.xls" else (0, 36, 80, 102)
        return ["".join(rows[r][c] for r in sorted({0, *range(top, bottom)})
                        for c in sorted({0, *range(left, right)}))
                for left, right in zip(widths, widths[1:])
                for top, bottom in zip(breaks, breaks[1:])]
    if scale == "page":
        breaks = (0, len(rows))
    return ["".join(cell for row in rows[top:bottom] for cell in row[left:right])
            for left, right in zip(widths, widths[1:])
            for top, bottom in zip(breaks, breaks[1:])]


def check_pasted_table(name, first, second, ops):
    a, b = (json.loads((root / (name + ".json")).read_text(encoding="utf-8"))
            for root in (first, second))
    if len(a["source_sha256"]) != 32 or a["source_sha256"] != b["source_sha256"]:
        raise ValueError(f"{name}: different source documents")
    if a["content"]["Text"] != b["content"]["Text"]:
        raise ValueError(f"{name}: different table content")
    pages = []
    baselines = []
    for i, op in enumerate(ops):
        if isinstance(op, tuple) and op[0] == "page":
            pages.append([])
        elif isinstance(op, str):
            pages[-1].append(op)
            if op == "明" or baselines:
                if len(baselines) < 8:
                    baselines.append(float(ops[i-1].split()[-2]))
    text = ["".join(page) for page in pages]
    appended = name.startswith("appended-table.")
    returned = name.startswith("returned-")
    header = "品目総額" if appended or returned else "品名合計"
    if len(text) != 4 or not all(page.count(header) == 1 and "明細" in page
                                 and page.index(header) < page.index("明細") for page in text):
        raise ValueError(f"{name}: missing repeated header or detail rows")
    if "鉛筆" not in text[0] or "えんぴつ" not in text[0]:
        raise ValueError(f"{name}: missing Japanese text or ruby")
    edited = appended or name.startswith("edited-table.")
    paragraphs = [p["text"] for p in a["content"]["Text"]]
    if (paragraphs.count("最終明細102") != int(edited)
            or paragraphs.count("明細102") != int(not edited)
            or text[-1].count("最終明細102") != int(edited)):
        raise ValueError(f"{name}: unexpected last detail row in document or print")
    if name.endswith(".doc") and ops != list(commands(first / (name + "x.pdf"))):
        raise ValueError(f"{name}: DOC and DOCX print commands differ")
    details = [f"明細{r:03}1{r}" for r in range(3, 103)]
    if returned:
        del details[2:4]
        if "東京支店3015大阪支店4024" not in text[0] or "明細1021102" not in text[-1]:
            raise ValueError(f"{name}: incomplete table after transfer")
    if name.startswith("widened-table."):
        del details[2:4]
        values = ["東京支店", "3", "015", "受注", "担当甲", "大阪支店", "4", "024", "発送", "担当乙"]
        pos = paragraphs.index("東京支店")
        if (paragraphs[pos:pos+10] != values or "".join(values) not in text[0]
                or paragraphs[pos-5:pos] != ["明細004", "1", "4", "", ""]
                or paragraphs[pos+10:pos+15] != ["明細007", "1", "7", "", ""]):
            raise ValueError(f"{name}: incorrect values or displaced cells after widening")
    if appended:
        del details[2:4]
        details.append("明細1032206")
        expected = ["東京支店", "3", "015", "大阪支店", "4", "024"]
        pos = paragraphs.index("東京支店")
        last = paragraphs.index("最終明細102")
        if (paragraphs[pos:pos+6] != expected
                or paragraphs[last:last+6] != ["最終明細102", "1", "102", "追加明細103", "2", "206"]
                or "東京支店3015大阪支店4024" not in text[0]
                or "追加明細1032206" not in text[-1]
                or any(bad in "".join(text) for bad in ("不正", "隠れた値"))):
            raise ValueError(f"{name}: pasted or appended values differ")
    if re.findall(r"明細[0-9]+", "".join(text)) != details:
        raise ValueError(f"{name}: missing or incorrect quantities or amounts")
    top, middle, bottom, following = (baselines[i] for i in (0, 5, 6, 7))
    if (abs(top - following - 72) >= 0.1 or min(top - middle, middle - bottom) <= 15
            or abs((top + bottom) / 2 - middle) >= 3):
        raise ValueError(f"{name}: row height or vertical alignment changed")


def check_linked_report(name, ops):
    pages = []
    for op in ops:
        if isinstance(op, tuple) and op[0] == "page":
            pages.append([])
        elif isinstance(op, str):
            pages[-1].append(op)
    header = "項目合計"
    text = ["".join(page) for page in pages]
    if len(text) != 3 or not all(page.startswith(header) for page in text):
        raise ValueError(f"{name}: expected three pages with repeated column headings")
    label = "鳥取営業所向け年間保守サービス契約（機器の定期点検と夜間緊急対応を含む）"
    refreshed = name.startswith("refreshed.")
    expected = "手帳200鉛筆1030" if refreshed else "手帳200鉛筆950"
    expected += "".join(f"{label}{n:02}12345" for n in range(1, 61))
    if refreshed:
        expected += "付箋300"
    if "".join(page[len(header):] for page in text) != expected:
        raise ValueError(f"{name}: missing, duplicate or incorrect linked totals")


def check_edited(name, ops):
    if name == "edited-monthly.xlsx":
        check_monthly_sales(ops, edited=True)
        return
    if sum(isinstance(op, tuple) and op[0] == "page" for op in ops) != 1:
        raise ValueError(f"{name}: expected one printed page")
    text = "".join(op for op in ops if isinstance(op, str))
    for label in EDITED[name]:
        if label not in text:
            raise ValueError(f"{name}: missing {label!r} in {text!r}")
    if name == "edited-estimate.xlsx":
        index, = [i for i, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
        if ops[index][3] is None or ops[index-1].split()[:4] != [b"72", b"0", b"0", b"45"]:
            raise ValueError("Expected a transparent 25.4 mm image on the estimate")
    if name == "edited-roster.xlsx":
        if not text.index("青木") < text.index("佐藤") < text.index("山田"):
            raise ValueError("Incorrect roster order")


def check_center(mode, items):
    # The first clip is the printable area. The other clips bound four cells.
    boxes = [list(map(float, op.split()[:-1])) for op in items
             if isinstance(op, bytes) and op.endswith(b" re")]
    if not boxes or sum(isinstance(item, tuple) and item[0] == "page" for item in items) != 1:
        raise ValueError(f"{mode}: expected a printable table")
    x, y, w, h = boxes[0]
    cells = [b for b in boxes[1:] if b[2] < w and b[3] < h]
    if len(set(map(tuple, cells))) < 4:
        raise ValueError(f"{mode}: missing cell bounds")
    left = min(b[0] for b in cells) - x
    right = x + w - max(b[0] + b[2] for b in cells)
    bottom = min(b[1] for b in cells) - y
    top = y + h - max(b[1] + b[3] for b in cells)
    horizontal = mode in ("horizontal", "both")
    vertical = mode in ("vertical", "both")
    if (right <= 10 or bottom <= 10 or abs(left - (right if horizontal else 0)) >= 0.02
            or abs(top - (bottom if vertical else 0)) >= 0.02):
        raise ValueError(f"{mode}: unexpected table padding {left}, {right}, {top}, {bottom}")


def check_titles(mode, items):
    pages = []
    for item in items:
        if isinstance(item, tuple) and item[0] == "page":
            pages.append([])
        elif isinstance(item, str):
            pages[-1].append(item)
    if len(pages) < 4:
        raise ValueError(f"{mode}: too few pages for the repeat-title test")
    details = []
    for number, page in enumerate(pages, 1):
        text = "".join(page)
        values = re.findall(r"R(\d{3})C(\d{2})", text)
        rows = {int(r) for r, c in values}
        cols = sorted({int(c) for r, c in values})
        if not values or not len(values) == len(rows) * len(cols) == len(set(values)):
            raise ValueError(f"{mode}: missing or duplicate cells on page {number}")
        if (1 in cols) != (mode in ("columns", "both") or 2 in cols):
            raise ValueError(f"{mode}: wrong repeated column on page {number}")
        headers = [int(n) for n in re.findall(r"項目(\d+)", text)]
        if headers != (cols if mode in ("rows", "both") or 1 in rows else []):
            raise ValueError(f"{mode}: wrong repeated row on page {number}")
        details.extend((int(r), int(c)) for r, c in values if c != "01" or 2 in cols)
    if sorted(details) != [(r, c) for r in range(1, 131) for c in range(1, 11)]:
        raise ValueError(f"{mode}: expected all 1300 detail cells exactly once")


def check_fit_workbook(name, items):
    route, mode = Path(name).stem.split('-')
    width, height = 595.28, 841.89
    margin = 36
    if route == "paper":
        stock = {"wide": (841.89, 1190.55), "one": (595.28, 841.89), "actual": (419.53, 595.28)}
        width, height = stock[mode]
    elif route == "margins":
        margin = (10 if mode == "actual" else 25) * 72 / 25.4
    elif mode != "actual":
        width, height = height, width
    pages = []
    for index, item in enumerate(items):
        if isinstance(item, tuple) and item[0] == "page":
            _, _, w, h = map(float, items[index + 1].split())
            if abs(w - width) > 0.01 or abs(h - height) > 0.01:
                raise ValueError(f"{name}: page {item[1]+1} has incorrect paper size {w} x {h}")
            x, y, dx, dy, op = items[index + 3].split()
            edges = [float(x), float(y), w - float(x) - float(dx), h - float(y) - float(dy)]
            if op != b"re" or items[index + 4] != b"W" or any(abs(v - margin) > 0.01 for v in edges):
                raise ValueError(f"{name}: page {item[1]+1} has incorrect margins {edges}")
            pages.append([])
        elif isinstance(item, str):
            pages[-1].append(item)
    if (len(pages) == 1) != (mode == "one"):
        raise ValueError(f"{name}: unexpected page count {len(pages)}")
    headers = [int(label) for page in pages for label in re.findall(r"項目(\d+)", "".join(page))]
    if headers != list(range(1, 11)):
        raise ValueError(f"{name}: incorrect column headers")
    records = [re.findall(r"R(\d{3})C(\d{2})", "".join(page)) for page in pages]
    # The input CSV has ten 64 pt columns and 131 rows of 20 pt including
    # the header. Derive page boundaries without using Wxele's pagination.
    body_width, body_height = width - 2 * margin, height - 2 * margin
    scale = 1
    if mode in ("wide", "one"):
        scale = min(1, body_width / (10 * 64))
    if mode == "one":
        scale = min(scale, body_height / (131 * 20))
    # These simple sheets fit at the largest whole percentage below the limit.
    scale = int(100 * scale) / 100
    cols = int(body_width / (64 * scale) + 1e-6)
    rows = int(body_height / (20 * scale) + 1e-6)
    tiles = [(r, c) for c in range(1, 11, cols) for r in range(0, 131, rows)]
    if len(tiles) != len(records):
        raise ValueError(f"{name}: expected {len(tiles)} pages, got {len(records)}")
    for page, ((r, c), actual) in enumerate(zip(tiles, records), 1):
        expected = [(f"{i:03}", f"{j:02}") for i in range(max(1,r), min(131,r+rows))
                    for j in range(c, min(11,c+cols))]
        if actual != expected:
            raise ValueError(f"{name}: incorrect cell order or page break on page {page}")


def check_dragged_margins(name, items):
    pages = [i for i, item in enumerate(items) if isinstance(item, tuple) and item[0] == "page"]
    if len(pages) != 1:
        raise ValueError(f"{name}: expected one page")
    i = pages[0]
    _, _, width, height = map(float, items[i + 1].split())
    if abs(width - 595.28) > .01 or abs(height - 841.89) > .01:
        raise ValueError(f"{name}: expected portrait A4")
    x, y, dx, dy, op = items[i + 3].split()
    edges = [float(x), float(y), width - float(x) - float(dx), height - float(y) - float(dy)]
    # PDF clip coordinates start at the bottom left.
    expected = [31 * 72 / 25.4, 36, 36, 23.7 * 72 / 25.4]
    if op != b"re" or items[i + 4] != b"W" or any(abs(v - e) > .01 for v, e in zip(edges, expected)):
        raise ValueError(f"{name}: wrong print clip {edges}, expected {expected}")
    text = "".join(item for item in items if isinstance(item, str))
    if any(label not in text for label in ("商品", "数量", "鉛筆", "3")):
        raise ValueError(f"{name}: missing table text")


def print_pages(path):
    result = []
    for op in commands(path):
        if isinstance(op, tuple) and op[0] == "page":
            result.append([])
        else:
            result[-1].append(op)
    return result


BREAK_STAGES = ("split", "removed", "restored", "titles", "trailing")


def break_pages(stage):
    repeated = stage in ("titles", "trailing")
    # Derive each page from the source labels, independent of the layout engine.
    bands = [[1, 2, 3, 4], [2, 4, 5]] if stage == "trailing" else [
        [1], [2, 3], [2, 4, 5] if repeated else [4, 5]
    ]
    rows = [[1, 2, 3, 4, 5]] if stage == "removed" else bands
    expected = []
    for cols in bands:
        for group in rows:
            expected.append("".join(
                letter + (letter if row == 1 else str(row))
                for row in group for letter in ("ABCDE"[col - 1] for col in cols)
            ))
    return expected


def verify_break_pages(settings, pdf, stage):
    repeated = stage in ("titles", "trailing")
    assert settings["repeat_rows"] == ("2:2,4:4" if repeated else ""), stage
    assert settings["repeat_columns"] == ("B:B,D:D" if repeated else ""), stage
    breaks = [4] if stage == "trailing" else [1, 3]
    assert settings["row_breaks"] == ([] if stage == "removed" else breaks), stage
    assert settings["column_breaks"] == breaks, stage
    pages = print_pages(pdf)
    actual = ["".join(op for op in page if isinstance(op, str)) for page in pages]
    expected = break_pages(stage)
    assert actual == expected, (stage, actual, expected)
    print(stage, len(pages), "pages verified")


def check_invoice(name, path):
    pages = ["".join(op for op in page if isinstance(op, str)) for page in print_pages(path)]
    if name.endswith("-calculated.xlsx"):
        labels = ("ITEM-02", "Annual", "inspection", "equipment", "176,000")
        if len(pages) != 1 or not all(label in pages[0] for label in labels):
            raise ValueError(f"{name}: missing calculated invoice detail or total")
        return
    if len(pages) != 4 or any(page.count("品名・内容") != 1 for page in pages):
        raise ValueError(f"{name}: unexpected pagination or missing heading")
    items = [f"追加作業{i:02}" for i in range(1, 41)]
    for page in pages:
        count = sum(page.count(item) for item in items)
        if page.count("完了報告書") != count:
            raise ValueError(f"{name}: missing or split item description")
    if any("".join(pages).count(item) != 1 for item in items):
        raise ValueError(f"{name}: lost or duplicated item")
    if not all(label in pages[-1] for label in ("追加作業40", "小計", "消費税", "147,400", "お振込先")):
        raise ValueError(f"{name}: incomplete final page")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    parser.add_argument("--six-formats", action="store_true")
    parser.add_argument("--ime-edits", action="store_true",
                        help="Include all six IME fixtures and require 東京 in each PDF")
    parser.add_argument("--report", action="store_true")
    parser.add_argument("--page-parity", action="store_true")
    parser.add_argument("--time-workbooks", action="store_true")
    parser.add_argument("--sales-tables", action="store_true")
    parser.add_argument("--monthly-sales", action="store_true")
    parser.add_argument("--extended-reports", action="store_true")
    parser.add_argument("--linked-reports", action="store_true")
    parser.add_argument("--edited-word-picture", action="store_true")
    parser.add_argument("--phonetic-samples", action="store_true")
    parser.add_argument("--ranked-sales", action="store_true")
    parser.add_argument("--invoices", action="store_true")
    parser.add_argument("--edited-workbooks", action="store_true")
    parser.add_argument("--selection-scales", action="store_true")
    parser.add_argument("--windows-break-edits", type=Path,
                        help="Also compare the independent --print-breaks-only Windows saves")
    parser.add_argument("--print-breaks", action="store_true")
    parser.add_argument("--chart-columns", action="store_true")
    parser.add_argument("--multi-selection", action="store_true")
    parser.add_argument("--multi-selection-edits", action="store_true")
    parser.add_argument("--selection-titles", action="store_true")
    parser.add_argument("--table-layouts", action="store_true")
    parser.add_argument("--returned-tables", action="store_true")
    parser.add_argument("--appended-tables", action="store_true")
    parser.add_argument("--widened-tables", action="store_true")
    parser.add_argument("--separated-sums", action="store_true")
    parser.add_argument("--fit-workbooks", action="store_true")
    parser.add_argument("--print-layout-workbooks", action="store_true")
    parser.add_argument("--dragged-margins", action="store_true")
    parser.add_argument("--page-setup-workbooks", action="store_true")
    parser.add_argument("--previews", action="store_true", help="Compare all -PrintPreviews PNGs byte for byte")
    args = parser.parse_args()
    formats = ("xlsx", "xls", "docx", "doc", "pptx", "ppt")
    extra = formats if args.six_formats or args.ime_edits else ()
    failures = []
    if args.report:
        extra += ("月次報告書.docx",)
    if args.monthly_sales or args.page_parity:
        extra += ("売上月報.xlsx",)
    linked = ("linked.xlsx", "linked.xls")
    if args.extended_reports:
        linked += ("refreshed.xlsx", "refreshed.xls")
        extra += ("pasted-table.docx", "edited-table.docx", "edited-table.doc")
    returned = ("returned-docx.xlsx", "returned-doc.xlsx")
    layout_docs = ("returned-docx.docx", "returned-doc.docx")
    sized = ("sized-docx.xlsx", "sized-doc.xlsx")
    selections = {}
    if args.print_breaks or args.windows_break_edits:
        for ext in ("xls", "xlsx"):
            for stage in BREAK_STAGES:
                selections[f"break-{stage}.{ext}"] = break_pages(stage)
    if args.chart_columns:
        cells = "地域売上利益東京9991214台北2123서울3133"
        for mode in ("headers", "raw", "plain"):
            categories = "地域東京台北서울" if mode == "raw" else "東京台北서울"
            legend = "売上利益" if mode == "headers" else "系列1系列2"
            chart = f"051015202530{categories}{legend}グラフ"
            selections[f"chart-{mode}.xlsx"] = [cells + chart, chart]
    if args.multi_selection or args.multi_selection_edits:
        # A3:E3 after copy, delete, Ctrl+Enter, column resize and row resize.
        selections["multi-result.xlsx"] = ["10081010010"]
        selections["multi-cleared.xlsx"] = ["810010"]
        for stage in ("filled", "widths", "heights"):
            selections[f"multi-{stage}.xlsx"] = ["1281110010"]
    if args.multi_selection_edits:
        selections["multi-formulas.xlsx"] = ["128111001021"]
        selections["multi-values.xlsx"] = ["12811100101111"]
        for stage in ("deleted", "hidden"):
            selections[f"multi-{stage}.xlsx"] = ["810010"]
        for stage in ("inserted", "fitted"):
            selections[f"multi-{stage}.xlsx"] = ["1281110010"]
        for ext in ("xls", "xlsx"):
            selections[f"multi-selected.{ext}"] = ["数量1224", "商品鉛筆手帳"]
            selections[f"multi-excluded.{ext}"] = ["数量", "24", "商品", "手帳"]
    if args.selection_scales:
        for source in sized + ("selection.xls",):
            for scale in ("sheet", "actual", "width", "page"):
                selections[f"selection-{scale}-{source}"] = selection_pages(source, scale)
    if args.selection_titles:
        for source in sized + ("selection.xls",):
            selections[f"selection-titles-{source}"] = selection_pages(source, "titles")
    extra += tuple(selections)
    if args.table_layouts:
        extra += layout_docs + sized
    if args.returned_tables:
        extra += returned
    if args.widened_tables:
        extra += ("widened-table.docx", "widened-table.doc")
    if args.separated_sums:
        extra += ("separated-sums.xlsx",)
    if args.appended_tables:
        extra += ("appended-table.docx", "appended-table.doc")
    if args.linked_reports or args.extended_reports:
        extra += linked
    if args.edited_word_picture:
        extra += ("edited-picture.docx",)
    phonetic_books = ("セルのふりがな.xls", "セルのふりがな.xlsx")
    if args.phonetic_samples:
        extra += phonetic_books
    if args.ranked_sales:
        extra += ("ranked-sales.xlsx", "ranked-sales-stale.xlsx")
    if args.invoices:
        extra += tuple(f"invoice-{ext}-{mode}.xlsx" for ext in ("xls", "xlsx")
                       for mode in ("pages", "calculated"))
    if args.edited_workbooks:
        extra += tuple(EDITED)
    if args.fit_workbooks:
        extra += ("fit-wide.xlsx", "fit-one.xlsx", "fit-actual.xlsx")
    if args.dragged_margins:
        extra += ("dragged.xlsx", "dragged.xls")
    if args.page_setup_workbooks:
        extra += tuple(f"{route}-{mode}.{ext}" for route in ("paper", "margins")
                       for mode in ("wide", "one", "actual") for ext in ("xlsx", "xls"))
    if args.print_layout_workbooks:
        for route, modes in (("center", ("horizontal", "both", "vertical", "off")),
                             ("titles", ("rows", "both", "columns", "off"))):
            extra += tuple(f"{route}-{mode}.{ext}" for mode in modes for ext in ("xlsx", "xls"))
    totals = {"append": "13000", "paste": "13900", "unique": "8600", "header": "12600", "sort": "12600"}
    clocks = {
        "clock-entry.xlsx": ("09:30", "18:00:15", "25:30:00", "2026-04-02"),
        "clock-converted.xlsx": ("168:30", "25:45:16", "00123", "12:60"),
        "clock-summary.xlsx": ("25:30:00", "8:30:00", "8:00:00", "9:00:00"),
    }
    if args.time_workbooks:
        extra += tuple(clocks)
    if args.sales_tables:
        extra += tuple(f"sales-{mode}-{part}" for mode in totals for part in ("sheet", "chart"))
    for name in SAMPLES + extra:
        a, b = (list(commands(root / (name + ".pdf"))) for root in (args.first, args.second))
        if a != b:
            index = next((n for n, pair in enumerate(zip(a, b)) if pair[0] != pair[1]), min(len(a),len(b)))
            failures.append(f"{name}: command {index} differs: {a[index:index+1]} vs {b[index:index+1]}")
            continue
        if args.windows_break_edits and name.startswith(("break-titles.", "break-trailing.")):
            stage, ext = name.removeprefix("break-").split(".")
            for size in ("short", "tall"):
                folder = args.windows_break_edits / f"{stage}-{size}-{ext}"
                if list(commands(folder / "estimate.pdf")) != a:
                    failures.append(f"{folder}: Windows ribbon output differs")
                else:
                    print(f"{folder.name}: independent Windows edit matches")
        if args.ime_edits and name in formats and not has_ime_edit(name, a):
            failures.append(f"{name}: missing printed IME edit")
        if name in selections:
            pages = print_pages(args.first / (name + ".pdf"))
            printed = ["".join(item for item in page if isinstance(item, str)) for page in pages]
            if printed != selections[name]:
                failures.append(f"{name}: selected values or page boundaries differ")
        if name in layout_docs:
            check_pasted_table(name, args.first, args.second, a)
        if name in sized:
            compare_workbook(name, args.first, args.second)
            model = json.loads((args.first / (name + ".json")).read_text(encoding="utf-8"))
            sheet = model["content"]["Sheets"][0]
            widths = [sheet["widths"][str(col)] for col in (5, 6, 7)]
            if (abs(widths[0] - 2 * widths[1]) > 1 or abs(widths[1] - widths[2]) > 1
                    or any(sheet["heights"][row] != 72 for row in ("3", "6"))
                    or sheet["cells"]["C2"]["input"] != "=B2*120"):
                failures.append(f"{name}: incorrect dimensions or changed formula")
            # Original, description/quantity and total occupy separate page bands.
            pages = ["".join(op for op in page if isinstance(op, str))
                     for page in print_pages(args.first / (name + ".pdf"))]
            if len(pages) != 9:
                failures.append(f"{name}: expected three columns of three pages")
                continue
            for index, (start, stop) in enumerate(((2, 37), (37, 81), (81, 103))):
                descriptions, amounts = "品目", "総額"
                for row in range(start, stop):
                    label, amount = {
                        2: ("😀鉛筆えんぴつ3", "360"),
                        5: ("東京支店3", "015"),
                        6: ("大阪支店4", "024"),
                    }.get(row, (f"明細{row:03}1", str(row)))
                    descriptions += label
                    amounts += amount
                if pages[3 + index] != descriptions or pages[6 + index] != amounts:
                    failures.append(f"{name}: mismatched descriptions or amounts on pages {4+index} and {7+index}")
        if name in returned:
            compare_workbook(name, args.first, args.second)
            pages = print_pages(args.first / (name + ".pdf"))
            text = "".join(item for item in a if isinstance(item, str))
            for label in ("😀鉛筆えんぴつ", "東京支店3015", "大阪支店4024", "明細1021102明細1021102"):
                if label not in text:
                    failures.append(f"{name}: missing printed table value {label}")
            for page_number, page in enumerate(pages, 1):
                printed = "".join(item for item in page if isinstance(item, str))
                if printed.count("品目総額") != 1:
                    failures.append(f"{name} page {page_number}: missing or duplicate table header")
                strokes = [page[i+3].split() for i, op in enumerate(page[:-3])
                           if op == b"0.20392157 0.4 0.6 RG"]
                if (len(strokes) != 2 or strokes[0][0] != strokes[1][0]
                        or abs(abs(float(strokes[0][1]) - float(strokes[1][1])) - 1.5) > .01):
                    failures.append(f"{name} page {page_number}: incorrect blue double border")
        if name in clocks:
            text = "".join(item for item in a if isinstance(item, str))
            missing = [value for value in clocks[name] if value not in text]
            if missing or "###" in text:
                failures.append(f"{name}: missing {missing} or clipped time values: {text}")
        if name.startswith("sales-"):
            _, mode, part = name.split("-")
            text = "".join(item for item in a if isinstance(item, str)).replace(",", "")
            if part == "chart":
                if "販売実績" in text or "日本語" not in text:
                    failures.append(f"{name}: missing category or included totals row")
            elif text.count("販売実績") != 1 or totals[mode] not in text or "999" in text:
                failures.append(f"{name}: incorrect total or print area")
        if name in ("pasted-table.docx", "edited-table.docx", "edited-table.doc",
                    "appended-table.docx", "appended-table.doc", "widened-table.docx", "widened-table.doc"):
            check_pasted_table(name, args.first, args.second, a)
        if name in linked:
            compare_workbook(name, args.first, args.second)
            check_linked_report(name, a)
        if name == "edited-picture.docx":
            check_edited_picture(name, args.first, args.second, a)
        if name in phonetic_books:
            text = "".join(op for op in a if isinstance(op, str))
            if "🦀 にほんご" not in text or "🦀 日本語" not in text or "とうきょうおおさか" not in text:
                failures.append(f"{name}: missing printed base or extracted reading: {text}")
        if name == "separated-sums.xlsx":
            compare_workbook(name, args.first, args.second)
            cells = json.loads((args.first / (name + ".json")).read_text(encoding="utf-8"))["content"]["Sheets"][0]["cells"]
            text = "".join(op for op in a if isinstance(op, str)).replace(",", "")
            if (cells["B4"]["input"] != "=SUM(B2:B3)" or cells["D4"]["input"] != "=SUM(D2:D3)"
                    or [cells[key]["value"] for key in ("B4", "D4")] != ["5", "1050"]
                    or cells["C4"]["input"] != "税込" or "合計5税込1050" not in text):
                failures.append(f"{name}: incorrect totals or overwritten note: {text}")
        if name in ("ranked-sales.xlsx", "ranked-sales-stale.xlsx"):
            compare_workbook(name, args.first, args.second)
            cells = json.loads((args.first / (name + ".json")).read_text(encoding="utf-8"))["content"]["Sheets"][0]["cells"]
            amounts = [cells[key]["value"] for key in ("B2", "C2", "D2", "E2", "F2")]
            text = "".join(op for op in a if isinstance(op, str)).replace(",", "")
            top = 900 if name.endswith("-stale.xlsx") else 700
            expected = [str(top), str(top), "500", "300", str(top + 800)]
            if amounts != expected or "".join(expected) not in text:
                failures.append(f"{name}: incorrect sales ranking or missing printed amount: {amounts}, {text}")
        if name.startswith("invoice-"):
            compare_workbook(name, args.first, args.second)
            check_invoice(name, args.first / (name + ".pdf"))
        if name in EDITED:
            compare_workbook(name, args.first, args.second)
            check_edited(name, a)
        if name == "売上月報.xlsx":
            check_monthly_sales(a)
        if name.startswith(("fit-", "paper-", "margins-")):
            check_fit_workbook(name, a)
        if name.startswith("dragged."):
            check_dragged_margins(name, a)
        if name.startswith("center-"):
            check_center(Path(name).stem.split("-")[1], a)
        if name.startswith("titles-"):
            check_titles(Path(name).stem.split("-")[1], a)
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
    if args.page_parity:
        full = print_pages(args.first / "売上月報.xlsx.pdf")
        if len(full) != 3 or not all(full):
            failures.append("Expected three nonempty monthly sales pages")
        for offset, name in enumerate(("monthly-odd.pdf", "monthly-even.pdf")):
            if any(print_pages(root / name) != full[offset::2] for root in (args.first, args.second)):
                failures.append(f"{name}: output differs from the selected original pages")
            else:
                print(f"{name}: matching print commands for selected pages")
    if failures:
        raise SystemExit("\n".join(failures))

if __name__ == "__main__":
    main()
