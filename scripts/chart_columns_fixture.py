"""Shared native GUI test for nonadjacent chart columns."""
from pathlib import Path
import runpy
import sys
import xml.etree.ElementTree as ET
import zipfile


def create(path):
    s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    rels = "http://schemas.openxmlformats.org/package/2006/relationships"
    with zipfile.ZipFile(path, 'x', zipfile.ZIP_DEFLATED) as z:
        z.writestr('[Content_Types].xml', '''<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
        <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
        <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
        <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>''')
        z.writestr('_rels/.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
        z.writestr('xl/_rels/workbook.xml.rels', f'<Relationships xmlns="{rels}"><Relationship Id="id1" Type="{r}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
        z.writestr('xl/workbook.xml', f'''<workbook xmlns="{s}" xmlns:r="{r}">
            <sheets><sheet name="帳票" sheetId="1" r:id="id1"/></sheets>
    </workbook>''')
        z.writestr('xl/worksheets/sheet1.xml', f'''<worksheet xmlns="{s}"><sheetData>
            <row r="1"><c r="A1" t="inlineStr"><is><t>地域</t></is></c><c r="C1" t="inlineStr"><is><t>売上</t></is></c><c r="D1" t="inlineStr"><is><t>利益</t></is></c></row>
            <row r="2"><c r="A2" t="inlineStr"><is><t>東京</t></is></c><c r="B2"><v>999</v></c><c r="C2"><v>12</v></c><c r="D2"><v>14</v></c></row>
            <row r="3"><c r="A3" t="inlineStr"><is><t>台北</t></is></c><c r="C3"><v>21</v></c><c r="D3"><v>23</v></c></row>
            <row r="4"><c r="A4" t="inlineStr"><is><t>서울</t></is></c><c r="C4"><v>31</v></c><c r="D4"><v>33</v></c></row>
            </sheetData></worksheet>''')


def verify(path, pdf, mode):
    assert mode in ("plain", "headers", "raw"), mode
    with zipfile.ZipFile(path) as book:
        part, = [name for name in book.namelist() if name.startswith("xl/charts/") and name.endswith(".xml")]
        chart = ET.fromstring(book.read(part))
        series = chart.findall(".//{*}ser")
        assert len(series) == 2, len(series)
        raw = mode == "raw"
        first = 1 if raw else 2
        labels = (["地域"] if raw else []) + ["東京", "台北", "서울"]
        for item, col, values in zip(series, "CD", [["12", "21", "31"], ["14", "23", "33"]]):
            if mode == "headers":
                title = item.find("{*}tx")
                assert title.find(".//{*}f").text == f"'帳票'!${col}$1"
                assert title.find(".//{*}pt/{*}v").text == {"C": "売上", "D": "利益"}[col]
            for tag, letter, expected in (("cat", "A", labels), ("val", col, values)):
                source = item.find("{*}" + tag)
                formula = source.find(".//{*}f").text
                assert formula == f"'帳票'!${letter}${first}:${letter}$4", formula
                cached = [v.text for v in source.findall(".//{*}pt/{*}v")]
                assert cached == expected, cached
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    ops = commands(pdf)
    text = "".join(v for v in ops if isinstance(v, str))
    legend = "売上利益" if mode == "headers" else "系列1系列2"
    assert f"東京台北서울{legend}グラフ" in text and "系列3" not in text, text
    print("Ctrl-drag C:D then A, insert, save, reopen and print two chart series passed")


def compare(windows, linux):
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    for mode in ("headers", "raw", "plain"):
        win = list(commands(windows / mode / "sales.pdf"))
        other = list(commands(linux / ("chart-" + mode) / "chart.pdf"))
        if not win or win != other:
            raise ValueError(f"{mode}: printed chart commands differ")
        print(f"{mode}: {len(win)} matching PDF commands")


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--compare":
        compare(Path(sys.argv[2]), Path(sys.argv[3]))
    elif len(sys.argv) == 2:
        create(sys.argv[1])
    else:
        verify(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
