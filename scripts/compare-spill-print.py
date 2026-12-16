"""Verify XLSX spill extents, cached values and print outputs after GUI edits."""
from pathlib import Path
import runpy
import subprocess
import sys
import zipfile
from xml.etree import ElementTree as ET

pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
area = "_xlfn.ANCHORARRAY('売上集計'!$G$2)"
sales = [("東京", 400), ("서울", 300), ("中文", 200), ("Việt", 100)]


def create(book, kind):
    source = Path(__file__).resolve().parents[1] / "examples/売上集計.xlsx"
    with zipfile.ZipFile(source) as src, zipfile.ZipFile(book, "x") as out:
        for part in src.namelist():
            data = src.read(part)
            if part == "xl/workbook.xml":
                names = f'<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">{area}</definedName></definedNames>'
                data = data.replace(b"</sheets>", b"</sheets>" + names.encode())
            elif part == "xl/worksheets/wxele-sheet1.xml":
                formula = "_xlfn.SEQUENCE(A1,2,101)"
                rows = []
                if kind == "sales":
                    formula = "_xlfn.TAKE(_xlfn._xlws.SORT(_xlfn.VSTACK(A2:B3,D2:E3),2,-1),A1)"
                # The first table is in ascending order. The highest two amounts are
                # deliberately split between the two input ranges.
                for r, left, right in [(2, 2, 0), (3, 1, 3)]:
                    cells = []
                    if kind == "sales":
                        for col, price, i in (("A", "B", left), ("D", "E", right)):
                            name, amount = sales[i]
                            cells.append(f'<c r="{col}{r}" t="inlineStr"><is><t>{name}</t></is></c>'
                                         f'<c r="{price}{r}"><v>{amount}</v></c>')
                    if r == 2:
                        cells.append(f'<c r="G2"><f>{formula}</f></c>')
                    rows.append(f'<row r="{r}">{"".join(cells)}</row>')
                data = f"""<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetFormatPr defaultColWidth="15" defaultRowHeight="20"/>
<sheetData><row r="1"><c r="A1"><v>3</v></c></row>{"".join(rows)}
<row r="9"><c r="I9" t="inlineStr"><is><t>非公開</t></is></c></row></sheetData></worksheet>"""
            out.writestr(part, data)


def check(book, pdf, rows, kind):
    with zipfile.ZipFile(book) as z:
        workbook = ET.fromstring(z.read("xl/workbook.xml"))
        assert workbook.findtext(".//{*}definedName[@name='_xlnm.Print_Area']") == area
        sheet = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
    cells = {c.get("r"): c for c in sheet.findall(".//{*}c")}
    assert cells["A1"].findtext("{*}v") == str(rows)
    assert cells["G2"].get("cm")
    formula = cells["G2"].find("{*}f")
    assert formula.get("ref") == f"G2:H{rows + 1}"
    assert formula.get("t") == "array"
    assert "A1" in formula.text
    if kind == "sales":
        for function in ("TAKE", "SORT", "VSTACK"):
            assert function + "(" in formula.text, formula.text
    expected = []
    for r in range(2, 6):
        for j, col in enumerate("GH"):
            cell = cells.get(f"{col}{r}")
            if r > rows + 1:
                assert cell is None or not cell.findtext("{*}v"), (r, col)
                continue
            value = str(sales[r-2][j] if kind == "sales" else 101 + (r-2)*2 + j)
            assert cell.findtext("{*}v") == value, (r, col, ET.tostring(cell))
            expected.append(value)
    page, = pages(pdf)
    text = "".join(op for op in page if isinstance(op, str))
    assert text == "".join(expected), (text, expected)
    print(book, rows, text)
    return page


def windows(folder, bundle, driver, kind):
    source = folder / "source.xlsx"
    for rows, mode in [(4, "--spill-four"), (2, "--spill-two")]:
        out = folder / f"windows-{rows}"
        book, pdf, png = out / "sales.xlsx", out / "sales.pdf", out / "sales.png"
        exe = [bundle / "wxele.exe", "--portable-fonts"]
        for cmd in ([driver, bundle, source, out, mode], [*exe, "--export-print", book, pdf],
                    [*exe, "--render", book, png, "--print-layout", "--page", "1"]):
            subprocess.run(cmd, stdin=subprocess.DEVNULL, check=True, timeout=75)
        linux = folder / str(rows)
        assert check(book, pdf, rows, kind) == check(linux.with_suffix(".xlsx"), linux.with_suffix(".pdf"), rows, kind)
        assert png.read_bytes() == linux.with_suffix(".png").read_bytes()
        source = book


if __name__ == "__main__":
    action, kind, *args = sys.argv[1:]
    if kind not in ("sales", "sequence"):
        raise SystemExit("Expected sales or sequence")
    if action == "create":
        create(Path(args[0]), kind)
    elif action == "check":
        check(Path(args[0]), Path(args[1]), int(args[2]), kind)
    elif action == "windows":
        windows(*map(Path, args), kind)
    else:
        raise SystemExit("Expected create, check or windows")
