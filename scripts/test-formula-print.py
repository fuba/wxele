"""Check formula review and result printing with a protected XLSX input form."""
from pathlib import Path
import json
import runpy
import subprocess
import sys
import tempfile
import zipfile

import protected_sheet


def check(binary, root):
    original = root / "original.xlsx"
    protected_sheet.create(original)
    pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
    for review in (False, True):
        path = root / ("review.xlsx" if review else "result.xlsx")
        with zipfile.ZipFile(original) as src, zipfile.ZipFile(path, "x") as dst:
            for name in src.namelist():
                data = src.read(name)
                if name == "xl/worksheets/wxele-sheet1.xml":
                    if not review:
                        data = data.replace(b'showFormulas="1"', b'showFormulas="0"')
                    data = data.replace(b'<sheetData>', b'<cols><col min="1" max="1" width="36" customWidth="1"/></cols><sheetData>')
                    data = data.replace(b'</sheetData>', (
                        b'<row r="3"><c r="A3"><f>_xlfn.LET(_xlpm.qty,A1,_xlpm.qty*2)</f><v>6</v></c></row>'
                        b'<row r="4"><c r="A4" t="str"><f>_xlfn.FORMULATEXT(B1)</f><v>=A1*10</v></c></row>'
                        b'</sheetData>'))
                dst.writestr(name, data)
        args = [binary, "--portable-fonts"]
        model = json.loads(subprocess.check_output([*args, "--inspect", path], timeout=30))
        cells = model["content"]["Sheets"][0]["cells"]
        assert cells["A3"]["display"] == "6"
        print("FORMULATEXT", cells["A4"]["display"])
        pdf = path.with_suffix(".pdf")
        subprocess.run([*args, "--export-print", path, pdf], check=True, timeout=30)
        text = "".join(op for page in pages(pdf) for op in page if isinstance(op, str))
        print(path.name, text)
        assert cells["A4"]["display"] == "#N/A"
        assert "A1*10" not in text and "_xlfn." not in text and "_xlpm." not in text
        if review:
            assert "=LET(qty,A1,qty*2)" in text and "=FORMULATEXT(B1)" in text
        else:
            assert "#N/A" in text and "=LET" not in text


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check(sys.argv[1], Path(folder))
