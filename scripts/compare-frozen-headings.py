"""Compare heading menu edits saved by isolated Linux and Windows desktops.

Run scripts/test-linux-range-drag.sh <binary> freeze <new-relative-folder>
first. Use WSL paths relative to the checkout for the Windows process.
"""
import argparse
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET
import zipfile


def inspect(path):
    with zipfile.ZipFile(path) as book:
        root = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
    pane = root.find("./{*}sheetViews/{*}sheetView/{*}pane")
    if pane is None or any(pane.get(k) != v for k, v in {
        "xSplit": "2", "ySplit": "2", "state": "frozen", "topLeftCell": "C3"
    }.items()):
        raise ValueError(f"{path}: unexpected pane {None if pane is None else pane.attrib}")
    cells = {c.get("r"): (c.findtext("{*}f"), c.findtext("{*}v"))
             for c in root.findall("./{*}sheetData/{*}row/{*}c")}
    for key, expected in {"A1": (None, "7"), "B1": ("A1*3", "21"), "C1": ("B1+1", "22")}.items():
        if cells.get(key) != expected:
            raise ValueError(f"{path}: {key} expected {expected}, got {cells.get(key)}")
    return pane.attrib, cells


def compare(folder, bundle, driver):
    windows = folder / "windows"
    subprocess.run([driver, bundle, folder / "source.xlsx", windows, "--sheet-freeze"],
                   stdin=subprocess.DEVNULL, timeout=65, check=True)
    if inspect(folder / "linux.xlsx") != inspect(windows / "sales.xlsx"):
        raise ValueError("Windows and Linux saved different pane settings or cells")
    print("Matching frozen rows 1:2, columns A:B, scroll origin C3 and formula results")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("folder", "bundle", "driver"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    compare(args.folder, args.bundle, args.driver)
