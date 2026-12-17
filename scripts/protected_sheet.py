"""Protected input form shared by isolated desktop tests."""
from pathlib import Path
import runpy
import sys
import xml.etree.ElementTree as ET
import zipfile


def create(path, allow_format=False, vertical=False):
    with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(path, "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/styles.xml":
                data = data.replace(b'<cellXfs count="3">', b'<cellXfs count="5">').replace(
                    b'</cellXfs>', b'<xf xfId="0" applyProtection="1"><protection locked="0"/></xf>'
                    b'<xf xfId="0" applyProtection="1"><protection hidden="1"/></xf></cellXfs>')
            elif name == "xl/worksheets/wxele-sheet1.xml":
                data = (b'<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                        b'<sheetViews><sheetView workbookViewId="0" showFormulas="1"/></sheetViews>'
                        b'<sheetData><row r="1"><c r="A1" s="3"><v>3</v></c>'
                        b'<c r="B1" s="4"><f>A1*10</f><v>30</v></c>'
                        b'<c r="C1"><f>A1+5</f><v>8</v></c><c r="D1" s="3"/></row>'
                        b'<row r="2"><c r="E2" s="3"/></row></sheetData>'
                        b'<sheetProtection sheet="1" objects="1" password="0AB1"/></worksheet>')
            if vertical and name == "xl/worksheets/wxele-sheet1.xml":
                data = data.replace(b'</sheetData>', b'<row r="3"><c r="A3" s="3"/></row></sheetData>')
            if allow_format and name == "xl/worksheets/wxele-sheet1.xml":
                data = data.replace(b'<sheetProtection ', b'<sheetProtection formatCells="0" ')
            dst.writestr(name, data)


def verify(path, cells):
    assert cells["A1"]["input"] == "7" and cells["A1"]["style"]["unlocked"]
    assert cells["B1"]["input"] == "=A1*10" and cells["B1"]["value"] == "70"
    assert cells["B1"]["style"]["formula_hidden"]
    assert cells["E2"]["input"] == "8", cells.get("E2")
    assert cells["D1"]["input"] == "30" and cells["D1"]["style"]["unlocked"], cells.get("D1")
    with zipfile.ZipFile(path) as z:
        protection = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml")).find("{*}sheetProtection")
        assert protection.get("sheet") == "1" and protection.get("password") == "0AB1"


def verify_print(pdf):
    pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(pdf))
    printed = "".join(op for page in pages for op in page if isinstance(op, str))
    assert "70" in printed and "A1*10" not in printed and "=A1+5" in printed, printed
    print("Protected print:", printed)
    return pages


if __name__ == "__main__":
    create(sys.argv[1], sys.argv[2:] == ["protected-format"])
