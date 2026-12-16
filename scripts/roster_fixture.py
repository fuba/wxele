"""A sortable XLSX roster with readings supplied separately in column B."""
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile
import json
import subprocess

ROWS = [
    ("氏名", "よみ", "住所"),
    ("小松", "こまつ", "서울"),
    ("鈴木", "すゞき", "Việt🦀"),
    ("高野", "ｺｰﾉ", "上海"),
]
ORDER = [0, 3, 1, 2]
SHEET = "xl/worksheets/wxele-sheet1.xml"


def create(path, *, stale=False):
    sheet = ET.Element("worksheet", xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main")
    data = ET.SubElement(sheet, "sheetData")
    for number, values in enumerate(ROWS, 1):
        row = ET.SubElement(data, "row", r=str(number))
        for column, value in zip("ABC", values):
            cell = ET.SubElement(row, "c", r=f"{column}{number}", t="inlineStr")
            inline = ET.SubElement(cell, "is")
            ET.SubElement(inline, "t").text = value
            if stale and number == 2 and column == "A":
                # Right column contains the correction. Add alone must not replace it.
                cell.set("ph", "1")
                ET.SubElement(ET.SubElement(inline, "rPh", sb="0", eb="2"), "t").text = "こまづ"
                ET.SubElement(inline, "phoneticPr", fontId="0", type="Hiragana", alignment="center")
    with ZipFile(Path("examples") / "売上集計.xlsx") as source, ZipFile(path, "x") as output:
        assert SHEET in source.namelist()
        for part in source.namelist():
            output.writestr(part, ET.tostring(sheet, encoding="utf-8") if part == SHEET else source.read(part))


def verify(binary, path):
    raw = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                  stdin=subprocess.DEVNULL, timeout=30)
    cells = json.loads(raw)["content"]["Sheets"][0]["cells"]
    with ZipFile(path) as book:
        sheet = ET.fromstring(book.read(SHEET))
        strings = []
        if "xl/sharedStrings.xml" in book.namelist():
            strings = list(ET.fromstring(book.read("xl/sharedStrings.xml")))
        for number, original in enumerate(ORDER, 1):
            actual = tuple(cells[f"{col}{number}"]["display"] for col in "ABC")
            assert actual == ROWS[original], (number, actual)
            name = sheet.find(f".//{{*}}c[@r='A{number}']")
            assert name is not None
            value = strings[int(name.findtext("{*}v"))] if name.get("t") == "s" else name
            runs = [(r.get("sb"), r.get("eb"), r.findtext("{*}t")) for r in value.findall(".//{*}rPh")]
            expected = [("0", "2", actual[1])] if original else []
            assert runs == expected, (number, runs)
    print_roster(binary, path)
    print("Verified roster order, addresses, phonetic spans and printed readings after XLSX reopen")


def print_roster(binary, path):
    import runpy
    path = Path(path)
    pdf = path.with_suffix(".pdf")
    preview = path.with_suffix(".png")
    for args in (["--export-print", path, pdf], ["--render", path, preview, "--print-layout", "--page", "1"]):
        subprocess.run([binary, "--portable-fonts", *args, "--locale", "ja-JP"],
                       check=True, stdin=subprocess.DEVNULL, timeout=60)
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    drawing = list(commands(pdf))
    assert sum(isinstance(op, tuple) and op[0] == "page" for op in drawing) == 1
    text = "".join(op for op in drawing if isinstance(op, str))
    # Each reading appears once above the name and once in its own column.
    expected = "".join(ROWS[0]) + "".join(
        name + reading * 2 + address for name, reading, address in (ROWS[i] for i in ORDER[1:])
    )
    assert text == expected, (text, expected)
    assert preview.read_bytes().startswith(b"\x89PNG\r\n\x1a\n")
    return drawing
