"""Generate and verify the same sales autofilter on both isolated desktops."""
from pathlib import Path
import runpy
import sys
import xml.etree.ElementTree as ET
import zipfile


def report_sheet(data, table):
    import re
    before, rest = data.decode().split('<sheetData>')
    rows, after = rest.split('</sheetData>')
    rows = re.sub(r'(<row r="|<c r="[A-D]|[BCD])([1-5])(?=["*:)]|</f>)',
                  lambda match: match[1] + str(int(match[2]) + 3), rows)
    title = ('<row r="1"><c r="A1" t="inlineStr"><is><t>4月売上</t></is></c></row>'
             '<row r="2" hidden="1"><c r="A2" t="inlineStr"><is><t>内部メモ</t></is></c></row>')
    if table:
        before = before.replace('<worksheet ', '<worksheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" ')
        after = '<sheetProtection sheet="1" autoFilter="0"/>' + after.replace(
            '</worksheet>', '<tableParts count="1"><tablePart r:id="rIdTable"/></tableParts></worksheet>')
    return (before.replace('A1:D5', 'A1:D8') + '<sheetData>' + title + rows + '</sheetData>' + after).encode()


def add_report_table(dst):
    ns = 'http://schemas.openxmlformats.org'
    dst.writestr('xl/worksheets/_rels/wxele-sheet1.xml.rels',
                 f'<Relationships xmlns="{ns}/package/2006/relationships">'
                 f'<Relationship Id="rIdTable" Type="{ns}/officeDocument/2006/relationships/table" '
                 'Target="../tables/table1.xml"/></Relationships>')
    columns = ''.join(f'<tableColumn id="{i}" name="{label}"/>'
                      for i, label in enumerate(["商品", "数量", "単価", "金額"], 1))
    dst.writestr('xl/tables/table1.xml',
                 f'<table xmlns="{ns}/spreadsheetml/2006/main" id="1" name="April" displayName="April" '
                 'ref="A4:D8" totalsRowCount="1"><autoFilter ref="A4:D7"/>'
                 f'<tableColumns count="4">{columns}</tableColumns></table>')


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
                if mode == 'save-report-blank':
                    data = data.replace('東京'.encode(), b'')
                if mode.startswith('save-report'):
                    data = report_sheet(data, mode == 'save-report-table')
            if mode == 'save-report-table' and name == '[Content_Types].xml':
                data = data.replace(b'</Types>', b'<Override PartName="/xl/tables/table1.xml" '
                                    b'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/></Types>')
            dst.writestr(name, data)
        if mode == 'save-report-table':
            add_report_table(dst)


def verify(book_path, mode, pdf):
    report = mode.startswith("save-report")
    with zipfile.ZipFile(book_path) as book:
        sheet = ET.fromstring(book.read('xl/worksheets/wxele-sheet1.xml'))
        host = sheet
        if mode in ('save-table', 'save-report-table'):
            assert sheet.find('{*}sheetProtection').get('autoFilter') == '0'
            assert sheet.find('{*}autoFilter') is None
            host = ET.fromstring(book.read('xl/tables/table1.xml'))
        auto = host.find('{*}autoFilter')
        assert sheet.find("{*}sheetPr").get("filterMode") == "1"
        assert auto.get('ref') == ('A4:D7' if report else 'A1:D4')
        assert auto.find('{*}filterColumn').get('colId') == '0'
        if mode == 'save-report-blank':
            assert auto.find('.//{*}filters').get('blank') == '1'
        else:
            assert auto.find('.//{*}filter').get('val') == '東京'
        assert [r.get('r') for r in sheet.findall('.//{*}row') if r.get('hidden') in ('1','true')] == (['2', '6'] if report else ['3'])
        total = sheet.find(".//{*}c[@r='D8']" if report else ".//{*}c[@r='D5']")
        assert total.findtext('{*}v') == '8600'
        if report:
            assert total.findtext('{*}f') == 'SUBTOTAL(9,D5:D7)'
    pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"](Path(pdf))
    printed = "".join(op for page in pages for op in page if isinstance(op,str))
    assert printed.count("東京") == (0 if mode == "save-report-blank" else 2) and "大阪" not in printed, printed
    if mode == "save-report-blank":
        assert all(value in printed for value in ("3600", "5000", "8600")), printed
    if report:
        assert '4月売上' in printed and '内部メモ' not in printed and '合計' in printed, printed
    print(mode, printed)


if __name__ == "__main__":
    if len(sys.argv) == 3:
        create(*sys.argv[1:])
    else:
        verify(*sys.argv[1:])
