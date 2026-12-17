"""Generate and independently check the saved Excel AutoFilter sales example."""
import argparse
import xml.etree.ElementTree as ET
import zipfile


def create(book, tail):
    with zipfile.ZipFile('examples/売上集計.xlsx') as src, zipfile.ZipFile(book, 'w') as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == 'xl/worksheets/wxele-sheet1.xml':
                row, other = (4, 5) if tail else (3, 2)
                data = data.replace(f'<row r="{row}" hidden="0"'.encode(),
                                    f'<row r="{row}" hidden="1"'.encode())
                data = data.replace(b'</sheetData>', b'</sheetData><autoFilter ref="A1:D4">'
                    b'<filterColumn colId="1"><filters><filter val="3"/><filter val="%d"/>'
                    b'</filters></filterColumn></autoFilter>' % other)
            dst.writestr(name, data)


def verify(book, tail, cleared=False, filled=False, cut=False):
    with zipfile.ZipFile(book) as z:
        sheet = ET.fromstring(z.read('xl/worksheets/wxele-sheet1.xml'))
    def check(label, actual, expected):
        if actual != expected:
            raise ValueError(f"{book}: {label} expected {expected!r}, got {actual!r}")

    auto = sheet.find('{*}autoFilter')
    check("filter range", auto.get('ref') if auto is not None else None, 'A1:D4')
    choices = auto.findall("{*}filterColumn[@colId='1']/{*}filters/{*}filter")
    check("quantity filter", sorted(f.get("val", "") for f in choices),
          ['3', '5'] if tail else ['2', '3'])
    hidden = [r.get('r') for r in sheet.findall('.//{*}row') if r.get('hidden') in ('1', 'true')]
    check("hidden rows", hidden, ['4'] if tail else ['3'])
    total = '2000' if tail else '3700'
    cells = {c.get('r'): (c.findtext('{*}f'), c.findtext('{*}v'))
             for c in sheet.findall('.//{*}c')}
    if cut:
        check("cut source", cells.get("C2", (None, None)), (None, None))
        check("hidden price", cells["C3"], (None, "800"))
        check("destination", cells["C4"], (None, "1200"))
        check("source amount", cells["D2"], ("B2*C4", "3600"))
        check("hidden amount", cells["D3"], ("B3*C3", "4000"))
        check("destination amount", cells["D4"], ("B4*C4", "2400"))
        check("total", cells["D5"], ("SUM(D2:D4)", "10000"))
        print("Filtered cut preserved C3 and recalculated total 10000", flush=True)
        return
    if filled:
        check("selection", sheet.find(".//{*}selection").get("sqref"), "C2:C4")
        for row, (price, amount) in enumerate([("1200", "3600"), ("800", "4000"), ("1200", "2400")], 2):
            check(f"C{row}", cells.get(f"C{row}"), (None, price))
            check(f"D{row}", cells.get(f"D{row}"), (f"B{row}*C{row}", amount))
        check("D5", cells.get("D5"), ("SUM(D2:D4)", "10000"))
        print("Filtered fill preserved C3 and recalculated total 10000", flush=True)
        return
    if cleared:
        check("selection", sheet.find(".//{*}selection").get("sqref"), "C2:C4")
        for row, value in enumerate((None, '800', None), 2):
            check(f"C{row}", cells.get(f"C{row}", (None, None)), (None, value))
            check(f"D{row}", cells.get(f"D{row}"), (f"B{row}*C{row}", '4000' if row == 3 else '0'))
        check("D5", cells.get("D5"), ("SUM(D2:D4)", "4000"))
        print("Filtered clear preserved C3 and total 4000", flush=True)
        return
    for row, value in enumerate(('1200', '800', '2500'), 2):
        check(f"C{row}", cells.get(f"C{row}"), (None, value))
    for ref, formula, value in [('C5', 'SUBTOTAL(109,C2:C4)', total), ('D5', 'SUM(D2:D4)', '12600')]:
        check(ref, cells.get(ref), (formula, value))
        print(ref, cells[ref], flush=True)



if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("create", "verify"))
    parser.add_argument("book")
    parser.add_argument("mode", choices=("filtered-tail", "saved-filter"))
    args = parser.parse_args()
    (create if args.action == "create" else verify)(args.book, args.mode == "filtered-tail")
