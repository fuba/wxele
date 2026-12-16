"""Check saved and printed number formats after two GUI paste operations."""
import runpy
import subprocess
import sys
from datetime import date
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED

pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
ns = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"


def create(path):
    template = Path(__file__).resolve().parents[1] / "examples/売上集計.xlsx"
    with ZipFile(template) as source, ZipFile(path, "x", ZIP_DEFLATED) as out:
        for name in source.namelist():
            data = source.read(name)
            if name == "xl/styles.xml":
                root = ET.fromstring(data)
                formats = ET.Element(ns + "numFmts", count="2")
                root.insert(0, formats)
                for i, code in enumerate(("yyyy/mm/dd", '#,##0"円"'), 164):
                    ET.SubElement(formats, ns + "numFmt", numFmtId=str(i), formatCode=code)
                styles = root.find(ns + "cellXfs")
                styles.clear()
                styles.set("count", "5")
                for i, fmt in enumerate(("0", "164", "165", "9", "0")):
                    ET.SubElement(styles, ns + "xf", numFmtId=fmt, applyNumberFormat="1",
                                  fontId="1" if i == 4 else "0", fillId="2" if i == 4 else "0",
                                  borderId="0", xfId="0", applyFont="1", applyFill="1")
                ET.register_namespace("", ns[1:-1])
                data = ET.tostring(root, encoding="utf-8")
            elif name.startswith("xl/worksheets/"):
                serial = (date(2026, 12, 16) - date(1899, 12, 30)).days
                targets = "".join(
                    f'<row r="{r}">' + "".join(
                        f'<c r="{col}{r}" s="4"><v>0</v></c>' for col in "ABCD"
                    ) + "</row>" for r in (3, 5)
                )
                data = f"""<worksheet xmlns="{ns[1:-1]}">
<cols><col min="1" max="4" width="19" customWidth="1"/></cols>
<sheetData><row r="1"><c r="A1" s="1"><v>{serial}</v></c>
<c r="B1" s="2"><v>12000</v></c><c r="C1" s="3"><v>0.1</v></c>
<c r="D1" s="2"><f>B1*(1+C1)</f><v>13200</v></c></row>{targets}</sheetData></worksheet>"""
            out.writestr(name, data)


def check(book, pdf):
    with ZipFile(book) as z:
        sheet = ET.fromstring(z.read(next(n for n in z.namelist() if n.startswith("xl/worksheets/"))))
        styles = ET.fromstring(z.read("xl/styles.xml"))
    cells = {c.get("r"): c for c in sheet.iter(ns + "c")}
    assert cells["D3"].find(ns + "f") is None
    assert abs(float(cells["D3"].findtext(ns + "v")) - 13200) < 1e-9
    assert cells["D5"].findtext(ns + "f") == "B5*(1+C5)"
    for col in "ABCD":
        for row in "35":
            cell = cells[col + row]
            xf = styles.find(ns + "cellXfs")[int(cell.get("s"))]
            assert styles.find(ns + "fonts")[int(xf.get("fontId"))].find(ns + "b") is not None
            fill = styles.find(ns + "fills")[int(xf.get("fillId"))]
            assert fill.find(".//" + ns + "fgColor").get("rgb").endswith("DCF0E6")
    page, = pages(pdf)
    text = "".join(op for op in page if isinstance(op, str))
    for label in ("2026/12/16", "12,000円", "10%", "13,200円"):
        assert text.count(label) == 3, (label, text)
    print(book, "saved styles, formulas and printed amounts verified")
    return page


if __name__ == "__main__":
    mode, *args = sys.argv[1:]
    if mode == "create":
        create(args[0])
    elif mode == "check":
        check(*map(Path, args))
    elif mode == "windows":
        folder, bundle, driver = map(Path, args)
        output = folder / "windows"
        saved, pdf = output / "sales.xlsx", folder / "windows.pdf"
        for command in ([driver, bundle, folder / "source.xlsx", output, "--paste-formats"],
                        [bundle / "wxele.exe", "--portable-fonts", "--export-print", saved, pdf]):
            subprocess.run(command, stdin=subprocess.DEVNULL, check=True, timeout=75)
        assert check(saved, pdf) == check(folder / "linux.xlsx", folder / "linux.pdf")
    else:
        raise SystemExit("Expected create, check or windows")
