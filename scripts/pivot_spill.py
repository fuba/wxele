"""Exercise a name-backed dynamic PivotTable source in the POI workbook."""
from pathlib import Path
import runpy
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED

source_name = "集計明細"
definition = "xl/pivotCache/pivotCacheDefinition1.xml"


def create(source, book):
    with ZipFile(source) as src, ZipFile(book, "x", ZIP_DEFLATED) as dst:
        for part in src.namelist():
            data = src.read(part)
            if part == "xl/workbook.xml":
                names = (f'<definedNames><definedName name="{source_name}">'
                         '_xlfn.ANCHORARRAY(Tabelle1!$J$1)</definedName></definedNames>')
                data = data.replace(b"</sheets>", b"</sheets>" + names.encode())
            elif part == definition:
                data = data.replace(b'ref="A1:C4"', f'name="{source_name}"'.encode())
            elif part == "xl/worksheets/sheet1.xml":
                text = data.decode().replace('ref="A1:G4"', 'ref="A1:N5"')
                head, rows = text.split("<sheetData>")
                data_rows, tail = rows.split("</sheetData>")
                lines = data_rows.split("</row>")
                assert len(lines) == 5
                lines[0] += '<c r="J1"><f>_xlfn.TAKE(A1:C5,N1)</f></c><c r="N1"><v>4</v></c>'
                for n in range(2, 5):
                    lines[n-1] += f'<c r="L{n}" s="1"/>'
                lines[-1] = ('<row r="5"><c r="A5" t="s"><v>3</v></c><c r="B5"><v>50.5</v></c>'
                             '<c r="C5" s="1"><v>44562</v></c><c r="L5" s="1"/></row>')
                data = head + "<sheetData>" + "</row>".join(lines).replace('spans="1:7"', 'spans="1:14"') + "</sheetData>" + tail
            dst.writestr(part, data)


def check(book, rows):
    with ZipFile(book) as z:
        def xml(part):
            return ET.fromstring(z.read(part))
        sheet = xml("xl/worksheets/sheet1.xml")
        assert sheet.findtext(".//{*}c[@r='N1']/{*}v") == str(rows)
        assert sheet.find(".//{*}c[@r='N2']/{*}v") is None
        assert sheet.find(".//{*}c[@r='J1']/{*}f").get("ref") == f"J1:L{rows}"
        cache = xml(definition)
        assert cache.find(".//{*}worksheetSource").get("name") == source_name
        assert int(cache.get("recordCount")) == rows - 1
        records = xml("xl/pivotCache/pivotCacheRecords1.xml")
        assert [float(row[1].get("v")) for row in records] == [1, 2, 3, 50.5][:rows-1]
        pivot = xml("xl/worksheets/sheet2.xml")
        total = float(pivot.findtext(".//{*}c[@r='D7']/{*}v"))
        assert total == (54.5 if rows == 5 else 4), total
        print(source_name, len(records), total)
    pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
    page, = pages(book.with_name(f"pivot-{rows}.pdf"))
    text = "".join(op for op in page if isinstance(op, str))
    expected = "51.5354.5" if rows == 5 else "134"
    assert text.endswith("Gesamtergebnis" + expected), text


if __name__ == "__main__":
    action, path, arg = sys.argv[1:]
    if action == "create":
        create(Path(path), Path(arg))
    elif action == "check":
        check(Path(path), int(arg))
    else:
        raise SystemExit("Expected create or check")
