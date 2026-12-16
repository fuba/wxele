"""Shared isolated Windows and Linux checks for filtered worksheet edits."""
import argparse
import io
from pathlib import Path
import xml.etree.ElementTree as ET
import zipfile

import saved_filter_fixture


def create(path, mode):
    if mode == "saved-filter":
        saved_filter_fixture.create(path, False)
    else:
        with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(path, "x") as dst:
            for name in src.namelist():
                data = src.read(name)
                if name == "xl/worksheets/wxele-sheet1.xml":
                    data = data.replace(b'<c r="B3" s="2"><v>5</v>', b'<c r="B3" s="2"><v>3</v>')
                    for row in range(2, 5):
                        end = data.index(b"</row>", data.index(f'<row r="{row}"'.encode()))
                        data = data[:end] + f'<c r="E{row}"><v>{900 + row}</v></c>'.encode() + data[end:]
                    data = data.replace(b"</sheetData>", b'</sheetData><autoFilter ref="A1:D4"/>')
                    data = data.replace(b'A1:D5', b'A1:E5')
                dst.writestr(name, data)
    ns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    with zipfile.ZipFile(io.BytesIO(path.read_bytes())) as src, zipfile.ZipFile(path, "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/worksheets/wxele-sheet1.xml":
                links = (f'<hyperlinks xmlns:r="{ns}"><hyperlink ref="A2" location="G2"/>'
                         '<hyperlink ref="A3" location="G3"/>'
                         '<hyperlink ref="A4" r:id="record4" tooltip="詳細"/></hyperlinks>')
                data = data.replace(b"<pageMargins", links.encode() + b"<pageMargins")
                assert b"record4" in data
            dst.writestr(name, data)
        dst.writestr("xl/worksheets/_rels/wxele-sheet1.xml.rels",
                     '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                     f'<Relationship Id="record4" Type="{ns}/hyperlink" TargetMode="External" '
                     'Target="https://example.invalid/item/4"/></Relationships>')



def verify(path, mode):
    with zipfile.ZipFile(path) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml"))
        rels = ET.fromstring(book.read("xl/worksheets/_rels/wxele-sheet1.xml.rels"))
    links = {link.get("ref"): link for link in sheet.findall(".//{*}hyperlink")}
    target = "A2" if mode == "saved-filter" else "A3"
    assert set(links) == ({"A2", "A3", "A4"} if target == "A2" else {"A2", "A3"}), links
    external = links[target]
    rid = external.get("{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id")
    assert external.get("tooltip") == "詳細" and rid, external.attrib
    assert any(r.get("Id") == rid and r.get("Target") == "https://example.invalid/item/4"
               and r.get("TargetMode") == "External" for r in rels)
    assert links["A4" if target == "A2" else "A2"].get("location") == "G2"
    if target == "A2":
        assert links["A3"].get("location") == "G3"
    print("Record hyperlinks verified", mode)
    cells = {c.get("r"): "".join(c.itertext()) for c in sheet.findall(".//{*}c")}
    assert sheet.find("{*}autoFilter").get("ref") == "A1:D4"
    if mode == "saved-filter":
        assert sorted(v.get('val') for v in sheet.findall('.//{*}filter')) == ["2", "3"]
        assert [r.get('r') for r in sheet.findall('.//{*}row') if r.get('hidden') in ('1', 'true')] == ["3"]
        for row, expected in enumerate([
            ("商品", "数量", "単価", "金額"),
            ("Tiếng Việt", "2", "2500", "B2*C25000"),
            ("中文 / 한국어", "5", "800", "B3*C34000"),
            ("日本語 🦀", "3", "1200", "B4*C43600"),
            ("合計", "SUM(B2:B4)10", "", "SUM(D2:D4)12600"),
        ], 1):
            actual = tuple(cells.get(f"{col}{row}", "") for col in "ABCD")
            assert actual == expected, (row, actual, expected)
        print("Saved filter sort preserved excluded row, formulas, header and total")
    else:
        for r in range(2, 5):
            assert cells.get(f"E{r}") == str(900 + r), cells
        assert cells["A1"] == "商品" and cells["A2"] == "日本語 🦀"
        assert cells["A3"] == "Tiếng Việt" and cells["D3"] == "B3*C35000"
        assert all(not cells.get(c + "4") for c in "ABCD")
        assert cells["A5"] == "合計" and cells["D5"] == "SUM(D2:D4)8600"
        print("Duplicate removal kept the unfiltered worksheet boundary and neighboring IDs")



if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("create", "verify"))
    parser.add_argument("path", type=Path)
    parser.add_argument("mode", choices=("saved-filter", "cleared-unique"))
    args = parser.parse_args()
    (create if args.action == "create" else verify)(args.path, args.mode)
