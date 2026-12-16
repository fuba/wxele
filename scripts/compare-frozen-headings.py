"""Compare heading menu edits saved by isolated Linux and Windows desktops.

Run scripts/test-linux-range-drag.sh <binary> freeze <new-relative-folder>
first. For --print-folder, also run the same command with freeze-print in a
separate new folder. Use freeze-dynamic for --dynamic-folder. Use WSL paths relative to the checkout for the Windows process.
"""
import argparse
import re
import runpy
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


def compare_titles(folder, bundle, driver, dynamic=False):
    windows = folder / "windows"
    mode = "--freeze-dynamic" if dynamic else "--freeze-print"
    if dynamic:
        with zipfile.ZipFile(folder / "source.xlsx") as book:
            root = ET.fromstring(book.read("xl/workbook.xml"))
        formula = root.findtext("./{*}definedNames/{*}definedName[@name='_xlnm.Print_Titles']", "")
        if formula.count("OFFSET(") != 2 or formula.count("$A$1") != 2:
            raise ValueError("Expected dynamic row and column titles controlled by A1")
    subprocess.run([driver, bundle, folder / "source.xlsx", windows, mode],
                   stdin=subprocess.DEVNULL, timeout=65, check=True)
    for path in (folder / "linux.xlsx", windows / "sales.xlsx"):
        with zipfile.ZipFile(path) as book:
            root = ET.fromstring(book.read("xl/workbook.xml"))
            sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        if sheet.find("./{*}sheetViews/{*}sheetView/{*}pane") is not None:
            raise ValueError(f"{path}: panes still frozen")
        titles = [(n.get("localSheetId"), n.text) for n in root.findall(
            "./{*}definedNames/{*}definedName[@name='_xlnm.Print_Titles']")]
        if titles != [("0", "'帳票'!$1:$2,'帳票'!$A:$B")]:
            raise ValueError(f"{path}: unexpected print titles {titles}")
    pdf = windows / "bands.pdf"
    subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print",
                    windows / "sales.xlsx", pdf], stdin=subprocess.DEVNULL, timeout=60, check=True)
    pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
    expected = ["".join(f"{c}{r}" for r in rows for c in cols)
                for cols in ("ABC", "ABD") for rows in ("123", "124")]
    if dynamic:
        expected = [page.replace("A1", "2") for page in expected]
    for path in (folder / "linux.pdf", pdf):
        actual = ["".join(op for op in page if isinstance(op, str)) for page in pages(path)]
        if actual != expected:
            raise ValueError(f"{path}: unexpected printed cells or page order {actual}")
    print("Matching print titles after unfreezing, all cells and order on four pages")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("folder", "bundle", "driver"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--print-folder", type=Path)
    parser.add_argument("--dynamic-folder", type=Path)
    args = parser.parse_args()
    compare(args.folder, args.bundle, args.driver)
    if args.print_folder:
        compare_titles(args.print_folder, args.bundle, args.driver)
    if args.dynamic_folder:
        compare_titles(args.dynamic_folder, args.bundle, args.driver, dynamic=True)
