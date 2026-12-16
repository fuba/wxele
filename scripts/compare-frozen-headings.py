"""Compare heading menu edits saved by isolated Linux and Windows desktops.

Run scripts/test-linux-range-drag.sh <binary> freeze <new-relative-folder>
first. Use WSL paths relative to the checkout for the Windows process.
"""
import argparse
import re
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


def coordinates(address):
    match = re.fullmatch(r"([A-Z]+)([1-9][0-9]*)", address)
    if not match:
        raise ValueError(f"Expected a cell address, got {address!r}")
    col = 0
    for ch in match[1]:
        col = 26 * col + ord(ch) - 64
    return col, int(match[2])


def verify_drag(path, held):
    with zipfile.ZipFile(path) as book:
        root = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
    view = root.find("./{*}sheetViews/{*}sheetView")
    pane = view.find("{*}pane")
    if pane is None or any(pane.get(k) != v for k, v in {
        "xSplit": "2", "ySplit": "2", "state": "frozen", "activePane": "bottomRight"
    }.items()):
        raise ValueError(f"{path}: lost frozen panes during drag")
    selection = view.find("{*}selection[@pane='bottomRight']")
    if selection is None or selection.get("activeCell") != "C3":
        raise ValueError(f"{path}: missing C3 drag anchor")
    first, _, end = selection.get("sqref", "").partition(":")
    origin = pane.get("topLeftCell", "")
    x, y = coordinates(origin)
    right, bottom = coordinates(end)
    if first != "C3" or not (3 < x < right and 3 < y < bottom):
        raise ValueError(f"{path}: inconsistent origin {origin} and range {first}:{end}")
    # The unaccelerated 85 ms timer moves at most 60 rows in five seconds.
    # Check actual travel, independent of the number of rows in the viewport.
    if held:
        valid = y - 3 > 60 and x - 3 > 30
    else:
        valid = x - 3 <= 8 and y - 3 <= 8
    if not valid:
        raise ValueError(f"{path}: unexpected travel to {origin}, ending at {end}")
    print(path.parent.name, "origin", origin, "selection", first + ":" + end)


def verify_fill(path):
    with zipfile.ZipFile(path) as book:
        root = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
    view = root.find("./{*}sheetViews/{*}sheetView")
    selection = view.find("{*}selection").get("sqref", "")
    match = re.fullmatch(r"A1:B([0-9]+)", selection)
    if not match or coordinates(view.get("topLeftCell", ""))[1] <= 61:
        raise ValueError(f"{path}: expected a sustained vertical fill, got {selection}")
    cells = {c.get("r"): (c.findtext("{*}f"), c.findtext("{*}v"))
             for c in root.findall("./{*}sheetData/{*}row/{*}c")}
    last = int(match[1])
    for row in range(1, last + 1):
        if cells.get(f"A{row}") != (None, "7") or cells.get(f"B{row}") != (f"A{row}*3", "21"):
            raise ValueError(f"{path}: wrong relative reference or value in row {row}")
    if cells.get("C1") != ("B1+1", "22") or len(cells) != 2 * last + 1:
        raise ValueError(f"{path}: changes outside {selection}")
    print("Windows fill", selection, "matching relative references and values")


def compare(folder, bundle, driver):
    windows = folder / "windows"
    subprocess.run([driver, bundle, folder / "source.xlsx", windows, "--sheet-freeze"],
                   stdin=subprocess.DEVNULL, timeout=65, check=True)
    if inspect(folder / "linux.xlsx") != inspect(windows / "sales.xlsx"):
        raise ValueError("Windows and Linux saved different pane settings or cells")
    print("Matching frozen rows 1:2, columns A:B, scroll origin C3 and formula results")
    for mode in ("short", "hold"):
        destination = folder / ("windows-" + mode)
        subprocess.run([driver, bundle, folder / "source.xlsx", destination, "--freeze-" + mode],
                       stdin=subprocess.DEVNULL, timeout=65, check=True)
        verify_drag(destination / "sales.xlsx", mode == "hold")
    destination = folder / "windows-fill"
    subprocess.run([driver, bundle, folder / "source.xlsx", destination, "--fill-hold"],
                   stdin=subprocess.DEVNULL, timeout=65, check=True)
    verify_fill(destination / "sales.xlsx")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("folder", "bundle", "driver"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    compare(args.folder, args.bundle, args.driver)
