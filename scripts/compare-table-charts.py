"""Compare independent Tab appends in Linux and Windows GUI runs.

Pass the WXELE_CHART_OUTPUT folder from test-linux-table-sort.sh and
the output of test-windows-isolated.py. Supply the Linux portable binary
to render the Linux workbooks, or put its chart PDFs alongside them.
"""
import argparse
from pathlib import Path
import runpy
import subprocess
import xml.etree.ElementTree as ET
import zipfile

import table_combo_chart


def series_data(book):
    with zipfile.ZipFile(book) as package:
        root = ET.fromstring(package.read("xl/charts/wxele-chart0-0.xml"))
    result = {}
    for series in root.findall(".//{*}ser"):
        index = series.find("{*}idx").get("val")
        for field in ("cat", "val"):
            node = series.find("{*}" + field)
            if node is None:
                continue
            levels = node.findall(".//{*}lvl") or [node]
            points = tuple(tuple((pt.get("idx"), pt.findtext("{*}v"))
                                 for pt in level.findall(".//{*}pt")) for level in levels)
            result[index, field] = node.findtext(".//{*}f"), points
    return result


def compare(linux, windows, binary):
    pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
    for kind in ("combo", "hierarchy", "ordinal"):
        left, right = linux / f"{kind}-append.xlsx", windows / kind / "sales.xlsx"
        first, second = linux / f"{kind}.pdf", right.with_suffix(".pdf")
        if binary:
            subprocess.run([binary, "--portable-fonts", "--export-print", left, first, "--chart", "1"],
                           check=True, stdin=subprocess.DEVNULL, timeout=60)
        for book, pdf in [(left, first), (right, second)]:
            table_combo_chart.verify(book, "append", pdf, kind)
        if series_data(left) != series_data(right):
            raise ValueError(f"{kind}: different source formulas or cached points")
        drawing = pages(first)
        if len(drawing) != 1 or drawing != pages(second):
            raise ValueError(f"{kind}: chart PDF drawing commands differ")
        print(f"{kind}: matching series, cached points and chart PDF")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("linux", type=Path)
    parser.add_argument("windows", type=Path)
    parser.add_argument("--linux-binary", type=Path)
    args = parser.parse_args()
    compare(args.linux, args.windows, args.linux_binary)
