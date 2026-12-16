"""Check rapid column and row drags through saved XLSX and PDF output."""
from pathlib import Path
import runpy
import subprocess
import sys
import zipfile
from xml.etree import ElementTree as ET

checks = runpy.run_path(str(Path(__file__).with_name("compare-pasted-dimensions.py")))
pages, marker = checks["pages"], checks["marker"]


def check(book, pdf, width, height, origin):
    with zipfile.ZipFile(book) as archive:
        sheet = ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
    cols = {c.get("min"): float(c.get("width")) for c in sheet.findall("./{*}cols/{*}col")}
    rows = {r.get("r"): float(r.get("ht")) for r in sheet.findall("./{*}sheetData/{*}row")
            if r.get("ht")}
    assert cols == {"1": width, "2": 9}, (book, cols)
    assert rows == {"1": height, "2": 21}, (book, rows)
    assert sheet.findtext(".//{*}c[@r='C3']/{*}f") == "A1+A2"
    page, = pages(pdf)
    x, y = marker(page)
    assert abs(x - origin[0] - (width - 21) * 5.25) < .01, (book, x)
    assert abs(origin[1] - y - (height - 30)) < .01, (book, y)
    print(book, width, height, x, y)
    return page


def main(folder, bundle=None, driver=None):
    source, = pages(folder / "source.pdf")
    origin = marker(source)
    results = {}
    for stage, width, height in [("both", 25, 48), ("width", 25, 30), ("original", 21, 30),
                                 ("redo-width", 25, 30), ("redo-both", 25, 48)]:
        page = check(folder / (stage + ".xlsx"), folder / (stage + ".pdf"), width, height, origin)
        if stage.startswith("redo-"):
            assert page == results[stage[5:]], stage
        results[stage] = page
        if bundle:
            output = folder / ("windows-" + stage)
            book, pdf = output / "sales.xlsx", output / "sales.pdf"
            for command in ([driver, bundle, folder / "source.xlsx", output, "--resize-" + stage],
                            [bundle / "wxele.exe", "--portable-fonts", "--export-print", book, pdf]):
                subprocess.run(command, stdin=subprocess.DEVNULL, check=True, timeout=75)
            assert check(book, pdf, width, height, origin) == page, stage


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
