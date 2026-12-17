"""Check keyboard selections by their formatting after saving and reopening."""
import json
import subprocess
import zipfile


def create(path):
    with zipfile.ZipFile("examples/売上集計.xlsx") as src, zipfile.ZipFile(path, "x") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/workbook.xml":
                data = data.replace(b"</sheets>", (
                    '</sheets><definedNames><definedName name="明細金額">'
                    "'売上集計'!$C$2:$C$3</definedName></definedNames>"
                ).encode())
            elif name == "xl/worksheets/wxele-sheet1.xml":
                data = (
                    '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
                    '<sheetData><row r="1"><c r="A1"><f>SUM(明細金額,B1)-B1</f><v>1050</v></c>'
                    '<c r="B1"><v>1</v></c></row>'
                    '<row r="2"><c r="A2"><v>2</v></c><c r="B2" t="str"><f>HYPERLINK("#C"&amp;(B1+2),"明細")</f><v>明細</v></c>'
                    '<c r="C2"><v>300</v></c></row>'
                    '<row r="3"><c r="C3"><v>750</v></c></row></sheetData>'
                    '<hyperlinks><hyperlink ref="A2" location="C2"/></hyperlinks></worksheet>'
                ).encode()
            dst.writestr(name, data)


def verify(binary, path):
    raw = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                  stdin=subprocess.DEVNULL, timeout=30)
    cells = json.loads(raw)["content"]["Sheets"][0]["cells"]
    assert cells["A1"]["input"] == "=SUM(明細金額,B1)-B1" and cells["A1"]["display"] == "1050"
    assert cells["B2"]["display"] == "明細"
    expected = {"bold": {"C2", "C3"}, "italic": {"A1", "B1", "C2", "C3"}, "underline": {"A1", "A2", "B1", "B2"}}
    actual = {key: {pos for pos, cell in cells.items() if cell["style"][key] not in (False, "none")} for key in expected}
    assert actual == expected, actual
    print("Static and calculated hyperlinks, named range, reference cycling, dependent and F8 selection verified after XLSX reopen")
