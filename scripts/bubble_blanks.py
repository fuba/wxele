"""Distinguish numeric zero, a missing coordinate and #N/A in printed bubbles."""
from pathlib import Path
import re
import runpy
import sys
import xml.etree.ElementTree as ET
import zipfile


def create(source, book):
    with zipfile.ZipFile(source) as src, zipfile.ZipFile(book, "x") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/worksheets/wxele-sheet1.xml":
                for row, value in [(2, '<c r="D2"><v>0</v></c>'), (3, ''),
                                   (4, '<c r="D4" t="e"><v>#N/A</v></c>')]:
                    data, count = re.subn(f'<c r="D{row}"[^>]*>.*?</c>'.encode(), value.encode(), data)
                    assert count == 1
            dst.writestr(name, data)


def verify(book, pdf, expected):
    with zipfile.ZipFile(book) as archive:
        chart = ET.fromstring(archive.read("xl/charts/wxele-chart0-0.xml"))
        sheet = ET.fromstring(archive.read("xl/worksheets/wxele-sheet1.xml"))
    assert float(sheet.findtext(".//{*}c[@r='D2']/{*}v")) == 0
    assert not sheet.findtext(".//{*}c[@r='D3']/{*}v")
    error = sheet.find(".//{*}c[@r='D4']")
    assert error.get("t") == "e" and error.findtext("{*}v") == "#N/A"
    if expected > 1:
        assert chart.find(".//{*}dispBlanksAs").get("val") == "zero"
    na = chart.find(".//{*}dispNaAsBlank")
    assert (na is not None and "1" in na.attrib.values()) == (expected == 3)
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    ops = list(commands(Path(pdf)))
    markers = []
    for i, op in enumerate(ops):
        if isinstance(op, bytes) and op.endswith(b" m") and i + 4 < len(ops):
            if all(isinstance(item, bytes) and item.endswith(b" c") for item in ops[i+1:i+5]):
                x = float(op.split()[0])
                y = float(ops[i+1].split()[-2])
                markers.append((x, y))
    assert len(markers) == expected, markers
    # With numeric zero, the blank and the error converted to zero, the
    # plotted quantities 3, 5 and 2 lie on the same horizontal axis.
    assert all(abs(y - markers[0][1]) < 0.01 for _, y in markers), markers
    if expected > 1:
        assert markers[0][0] < markers[1][0], markers
    if expected == 3:
        assert markers[2][0] < markers[0][0], markers
    print("Printed bubble positions:", markers)


if __name__ == "__main__":
    if sys.argv[1] == "create":
        create(sys.argv[2], sys.argv[3])
    elif sys.argv[1] == "verify":
        verify(sys.argv[2], sys.argv[3], int(sys.argv[4]))
    else:
        raise ValueError(sys.argv[1])
