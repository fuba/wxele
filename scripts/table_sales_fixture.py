"""Shared XLSX fixture and saved-record checks for isolated GUI tests."""
import argparse
import xml.etree.ElementTree as ET
import zipfile


def create(path, mode):
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(path, "x") as dst:
        for name in src.namelist():
            xml = src.read(name).decode()
            if name == "xl/workbook.xml":
                xml = xml.replace("</sheets>", """</sheets><definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">'売上集計'!$A$1:$D$5</definedName></definedNames>""")
            if name == "xl/worksheets/wxele-sheet1.xml":
                if mode == "unique":
                    xml = xml.replace('<c r="B3" s="2"><v>5</v>', '<c r="B3" s="2"><v>3</v>')
                xml = xml.replace("合計", "販売実績").replace('ref="A1:D5"', 'ref="A1:E5"')
                xml = xml.replace('</row><row r="4"', '<c r="E3"><v>999</v></c></row><row r="4"')
                rules = """<conditionalFormatting sqref="D2:D4">
                    <cfRule type="colorScale" priority="1"><colorScale>
                        <cfvo type="min"/><cfvo type="max"/>
                        <color rgb="FFFFE2E2"/><color rgb="FF93D399"/>
                    </colorScale></cfRule>
                </conditionalFormatting>
                <conditionalFormatting sqref="B2:B4 H2:H3">
                    <cfRule type="duplicateValues" priority="2"/>
                </conditionalFormatting>
                <dataValidations count="2">
                    <dataValidation type="whole" sqref="B2:B4 H2:H3" showErrorMessage="1">
                        <formula1>1</formula1><formula2>10</formula2>
                    </dataValidation>
                    <dataValidation type="list" sqref="C2:C4">
                        <formula1>"100,150,800,1200,2500"</formula1>
                    </dataValidation>
                </dataValidations>"""
                xml = xml.replace("<printOptions", rules + "<printOptions")
                xml = xml.replace("</worksheet>", f'<drawing xmlns:r="{rel}" r:id="rIdDrawing"/><tableParts xmlns:r="{rel}" count="1"><tablePart r:id="rIdTable"/></tableParts></worksheet>')
            if name == "[Content_Types].xml":
                xml = xml.replace("</Types>", '<Override PartName="/xl/charts/wxele-chart0-0.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/><Override PartName="/xl/drawings/wxele-drawing0.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/></Types>')
                xml = xml.replace("</Types>", '<Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/></Types>')
            dst.writestr(name, xml)
        dst.writestr("xl/worksheets/_rels/wxele-sheet1.xml.rels", f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdDrawing" Type="{rel}/drawing" Target="../drawings/wxele-drawing0.xml"/><Relationship Id="rIdTable" Type="{rel}/table" Target="../tables/table1.xml"/></Relationships>')
        with zipfile.ZipFile("examples/凡例上-棒.xlsx") as charts:
            for part in charts.namelist():
                if part.startswith("xl/drawings/"):
                    dst.writestr(part, charts.read(part))
                if part.startswith("xl/charts/"):
                    xml = charts.read(part).decode().replace("複数系列", "売上集計")
                    dst.writestr(part, xml.replace("$5</c:f>", "$4</c:f>"))
        columns = "".join(f'<tableColumn id="{i}" name="{label}"/>' for i, label in enumerate(["商品","数量","単価","金額"], 1))
        if mode in ("append", "paste"):
            columns = columns.replace('name="金額"/>', 'name="金額"><calculatedColumnFormula>B2*C2</calculatedColumnFormula></tableColumn>')
        dst.writestr("xl/tables/table1.xml", f'<table xmlns="{ns}" id="1" name="Sales" displayName="Sales" ref="A1:D5" totalsRowCount="1"><autoFilter ref="A1:D4"/><tableColumns count="4">{columns}</tableColumns></table>')


def verify(path, mode, categories="combo"):
    hierarchical = categories == "hierarchy"
    with zipfile.ZipFile(path) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/wxele-sheet1.xml"))
        table = ET.fromstring(book.read("xl/tables/table1.xml"))
        unique = mode == "unique"
        append = mode == "append"
        paste = mode == "paste"
        end = 7 if paste else 6 if append else 4 if unique else 5
        groups = sheet.findall("{*}conditionalFormatting")
        refs = {g.find("{*}cfRule").get("type"): g.get("sqref") for g in groups}
        assert len(groups) == 2 and refs == {
            "colorScale": f"D2:D{end-1}", "duplicateValues": f"B2:B{end-1} H2:H3"
        }, refs
        rules = sheet.findall(".//{*}dataValidation")
        refs = [r.get("sqref") for r in rules]
        assert refs == [f"B2:B{end-1} H2:H3", f"C2:C{end-1}"], refs
        assert rules[0].findtext("{*}formula2") == "10"
        assert rules[1].findtext("{*}formula1") == '"100,150,800,1200,2500"'
        chart = ET.fromstring(book.read("xl/charts/wxele-chart0-0.xml"))
        series = chart.findall(".//{*}ser")
        assert len(series) == 3
        for item, column in zip(series, "BCD"):
            for field, letter in [("cat", "A"), ("val", column)]:
                source = item.find("{*}" + field)
                if field == "cat" and categories == "ordinal":
                    assert source is None
                    continue
                ref = source.findtext(".//{*}f")
                last = "B" if hierarchical and field == "cat" else letter
                if hierarchical and field == "cat":
                    assert len(source.findall(".//{*}multiLvlStrCache/{*}lvl")) == 2
                assert ref.endswith(f"!${letter}$2:${last}${end-1}"), ref
                assert int(source.find(".//{*}ptCount").get("val")) == end-2
        amounts = [float(pt.findtext("{*}v")) for pt in series[2].find("{*}val").findall(".//{*}pt")]
        print("Chart amounts", amounts)
        assert sum(amounts) == (13900 if paste else 13000 if append else 8600 if unique else 12600)
        workbook = ET.fromstring(book.read("xl/workbook.xml"))
        area = workbook.find(".//{*}definedName[@name='_xlnm.Print_Area']").text
        assert area.endswith(f"!$A$1:$D${end}"), area
        assert table.get("ref") == f"A1:D{end}", table.attrib
        assert table.find("{*}autoFilter").get("ref") == f"A1:D{end-1}"
        assert table.get("totalsRowCount") == "1"
        shared = list(ET.fromstring(book.read("xl/sharedStrings.xml"))) if "xl/sharedStrings.xml" in book.namelist() else []
    cells = {cell.get("r"): cell for cell in sheet.findall(".//{*}c")}
    def value(address):
        cell = cells[address]
        if cell.get("t") == "s":
            cell = shared[int(cell.findtext("{*}v"))]
        return cell.findtext(".//{*}t") or cell.findtext("{*}v")
    labels = [value(f"A{row}") for row in range(2, end)]
    for item in series:
        if categories == "ordinal":
            continue
        cat = item.find("{*}cat")
        if hierarchical:
            detail, parent = cat.findall(".//{*}lvl")
            assert [pt.findtext("{*}v") for pt in detail.findall("{*}pt")] == [
                value(f"B{row}") for row in range(2, end)
            ]
            cat = parent
        cached = [point.findtext("{*}v") for point in cat.findall(".//{*}pt")]
        assert cached == labels, (cached, labels)
    if paste:
        assert [value(f"{col}5") for col in "ABCD"] == ["東京", "4", "100", "400"]
        assert [value(f"{col}6") for col in "ABCD"] == ["Việt 🦀", "6", "150", "900"]
        assert value("A7") == "販売実績" and value("B7") == "20" and value("D7") == "13900"
        for row in (5,6):
            assert cells[f"D{row}"].findtext("{*}f") == f"B{row}*C{row}"
        for col in "BD":
            assert cells[col+"7"].findtext("{*}f") == f"SUM({col}2:{col}6)"
        print("Verified two pasted records, calculated amounts and moved totals after undo/redo")
        return
    if append:
        assert value("A5").casefold() == "sales"
        assert [value(f"{col}5") for col in "BCD"] == ["4", "100", "400"]
        assert value("A6") == "販売実績" and value("B6") == "14" and value("D6") == "13000"
        assert cells["D5"].findtext("{*}f") == "B5*C5"
        for col in "BD":
            assert cells[col+"6"].findtext("{*}f") == f"SUM({col}2:{col}5)"
        print("Verified Tab append, calculated column, filter and totals")
        return
    if unique:
        assert [value(f"A{row}") for row in range(1,5)] == ["商品", "日本語 🦀", "Tiếng Việt", "販売実績"]
        assert value("E3") == "999" and value("D4") == "8600" and value("B4") == "5"
        assert cells["D3"].findtext("{*}f") == "B3*C3"
        for col in "BD":
            assert cells[col+"4"].findtext("{*}f") == f"SUM({col}2:{col}3)"
            assert col+"5" not in cells
        print("Verified smaller table, filter, moved formulas and totals after undo/redo")
        return
    labels = [value(f"A{row}") for row in range(1,6)]
    print(labels)
    assert labels == ["商品", "中文 / 한국어", "日本語 🦀", "Tiếng Việt", "販売実績"]
    assert value("E3") == "999" and value("D5") == "12600"
    for row in range(2,5):
        assert cells[f"D{row}"].findtext("{*}f") == f"B{row}*C{row}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["create", "verify"])
    parser.add_argument("path")
    parser.add_argument("mode", choices=["sort", "header", "unique", "append", "paste"])
    args = parser.parse_args()
    (create if args.action == "create" else verify)(args.path, args.mode)
