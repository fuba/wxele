"""Generate and verify the same sales autofilter on both isolated desktops."""
from pathlib import Path
import runpy
import sys
import xml.etree.ElementTree as ET
import zipfile


def create(book, mode):
    source = Path('examples/売上集計.xlsx')
    if mode == 'save-table':
        import table_sales_fixture
        source = Path(book).with_suffix('.source.xlsx')
        table_sales_fixture.create(source, 'append')
    with zipfile.ZipFile(source) as src, zipfile.ZipFile(book, "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/worksheets/wxele-sheet1.xml":
                if mode.startswith('save-'):
                    data = data.replace(b'SUM(D2:D4)', b'SUBTOTAL(9,D2:D4)')
                if mode == 'save-table':
                    data = data.replace(b'</sheetData>', b'</sheetData><sheetProtection sheet="1" autoFilter="0"/>')
                for label, region in [("日本語 🦀","東京"), ("中文 / 한국어","大阪"), ("Tiếng Việt","東京")]:
                    data = data.replace(label.encode(), region.encode())
            dst.writestr(name, data)


def verify(book_path, mode, pdf):
    with zipfile.ZipFile(book_path) as book:
        sheet = ET.fromstring(book.read('xl/worksheets/wxele-sheet1.xml'))
        host = sheet
        if mode == 'save-table':
            assert sheet.find('{*}sheetProtection').get('autoFilter') == '0'
            assert sheet.find('{*}autoFilter') is None
            host = ET.fromstring(book.read('xl/tables/table1.xml'))
        auto = host.find('{*}autoFilter')
        assert sheet.find("{*}sheetPr").get("filterMode") == "1"
        assert auto.get('ref') == 'A1:D4'
        assert auto.find('{*}filterColumn').get('colId') == '0'
        assert auto.find('.//{*}filter').get('val') == '東京'
        assert [r.get('r') for r in sheet.findall('.//{*}row') if r.get('hidden') in ('1','true')] == ['3']
        assert sheet.find(".//{*}c[@r='D5']").findtext('{*}v') == '8600'
    pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(pdf))
    printed = "".join(op for page in pages for op in page if isinstance(op,str))
    assert printed.count("東京") == 2 and "大阪" not in printed, printed
    print(mode, printed)


if __name__ == "__main__":
    if len(sys.argv) == 3:
        create(*sys.argv[1:])
    else:
        verify(*sys.argv[1:])
