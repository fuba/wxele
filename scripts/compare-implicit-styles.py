"""Compare before/after PDFs for a workbook with no explicit styles.

Run test-linux-range-drag.sh <linux binary> implicit <folder>, then run this
script with <folder> --windows <bundle> <isolated driver>. Use paths relative
to the checkout under WSL. The driver edits a copy on a private desktop.
"""
import argparse
from pathlib import Path
import runpy
import subprocess
import xml.etree.ElementTree as ET
import zipfile

scripts = Path(__file__).parent
pages = runpy.run_path(str(scripts / "compare-business-prints.py"))["print_pages"]
inspect = runpy.run_path(str(scripts / "compare-frozen-headings.py"))["inspect"]


def compare(folder, windows):
    source = folder / "source.xlsx"
    with zipfile.ZipFile(source) as package:
        if "xl/styles.xml" in package.namelist():
            raise ValueError("Expected a source workbook with implicit styles")
    original, = pages(folder / "source.pdf")
    text = "".join(op for op in original if isinstance(op, str))
    for label in ("商品", "東京", "报价", "견적", "Việt", "😀", "END"):
        if label not in text:
            raise ValueError(f"Missing {label!r} in {text!r}")

    def check_saved(path, pdf):
        inspect(path)
        with zipfile.ZipFile(path) as package:
            styles = ET.fromstring(package.read("xl/styles.xml"))
            if styles.find("./{*}fonts/{*}font/{*}name").get("val") != "Calibri":
                raise ValueError(f"Unexpected default font in {path}")
        if pages(pdf) != [original]:
            raise ValueError(f"Printing changed after saving {path}")
        print(f"{path}: frozen panes saved, identical multilingual print commands")

    check_saved(folder / "linux.xlsx", folder / "linux.pdf")
    if windows:
        bundle, driver = windows
        output = folder / "windows"
        subprocess.run([driver, bundle, source, output, "--sheet-freeze"],
                       stdin=subprocess.DEVNULL, timeout=65, check=True)
        saved = output / "sales.xlsx"
        for book in (source, saved):
            pdf = output / book.with_suffix(".pdf").name
            subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print", book, pdf],
                           stdin=subprocess.DEVNULL, timeout=60, check=True)
            if book == source and pages(pdf) != [original]:
                raise ValueError("Printing the original workbook differs on Windows and Linux")
        check_saved(saved, saved.with_suffix(".pdf"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--windows", nargs=2, type=Path, metavar=("BUNDLE", "DRIVER"))
    args = parser.parse_args()
    compare(args.folder, args.windows)
