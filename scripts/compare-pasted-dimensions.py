"""Compare PDF layout before and after pasting dimensions in the Linux GUI.

Run test-linux-range-drag.sh <linux-binary> <mode> <root>/<mode> for widths,
widths-heading, heights, heights-heading and layout first. Use checkout-relative WSL
paths for the Windows executable and root. Pass --driver with the isolated driver to
also perform the edits and check undo/redo on Windows with a private clipboard.
"""
import argparse
from pathlib import Path
import runpy
import subprocess
import xml.etree.ElementTree as ET
import zipfile


def marker(page):
    text = "".join(op for op in page if isinstance(op, str))
    if not text.endswith("END") or text.count("E") != 1:
        raise ValueError(f"Expected one E5 marker, got {text!r}")
    matrix = page[page.index("E") - 1].split()
    if matrix[:4] != [b"1", b"0", b"0", b"1"] or matrix[-1] != b"Tm":
        raise ValueError(f"Unexpected text transform {matrix}")
    return float(matrix[4]), float(matrix[5])


pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]


def check_displacement(folder, mode):
    before, = pages(folder / "source.pdf")
    after, = pages(folder / "linux.pdf")
    x, y = marker(before)
    moved_x, moved_y = marker(after)
    dx, dy = moved_x - x, y - moved_y
    # A first save must not shift the baseline when materializing default styles.
    expected = (61.5, 0) if mode.startswith("widths") else (0, 21)
    if mode == "layout":
        expected = (61.5, 21)
        undone, = pages(folder / "undo.pdf")
        if marker(undone) != (x, y) or pages(folder / "redo.pdf") != [after]:
            raise ValueError("Undo did not restore geometry or redo changed print output")
    if abs(dx - expected[0]) > .01 or abs(dy - expected[1]) > .01:
        raise ValueError(f"{mode}: unexpected E5 displacement {dx}, {dy}")
    return dx, dy, after


def check_edit(path, mode):
    layout = mode in ("layout", "layout-undo")
    undo = mode == "layout-undo"
    with zipfile.ZipFile(path) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        if layout:
            styles = ET.fromstring(book.read("xl/styles.xml"))
    rows = mode.startswith("heights")
    selection = sheet.find(".//{*}selection").get("sqref")
    if mode.endswith("-heading") and selection != ("A3:XFD3" if rows else "C1:C1048576"):
        raise ValueError(f"{path}: expected whole heading selection, got {selection}")
    if rows or layout:
        heights = {int(r.get("r")): float(r.get("ht")) for r in sheet.findall("./{*}sheetData/{*}row")
                   if r.get("customHeight") in ("1", "true")}
        expected = {1: 30, 2: 21} if undo else {1: 30, 2: 21, 3: 30, 4: 21}
        if heights != expected:
            raise ValueError(f"{path}: unexpected heights {heights}")
        address, formula, blank = "A3", "A1+A2", "A4"
    if not rows:
        widths = {i: float(c.get("width")) for c in sheet.findall("./{*}cols/{*}col")
                  for i in range(int(c.get("min")), int(c.get("max")) + 1)}
        expected = {1: 21, 2: 9} if undo else {1: 21, 2: 9, 3: 21, 4: 9}
        if widths != expected:
            raise ValueError(f"{path}: unexpected widths {widths}")
        address, formula, blank = "C1", "B1+1", "D1"
    if layout:
        address, formula, blank = "C3", "A1+A2", "D4"
        for cell in ("A1", "C3"):
            xf = int(sheet.find(f".//{{*}}c[@r='{cell}']").get("s", "0"))
            font = int(styles.find("{*}cellXfs")[xf].get("fontId", "0"))
            bold = styles.find("{*}fonts")[font].find("{*}b")
            is_bold = bold is not None and bold.get("val") not in ("0", "false")
            if is_bold != (cell == "A1" or not undo):
                raise ValueError(f"{path}: unexpected bold formatting at {cell}")
    if (sheet.findtext(f".//{{*}}c[@r='{address}']/{{*}}f") != formula
            or sheet.find(f".//{{*}}c[@r='{blank}']") is not None):
        raise ValueError(f"{path}: paste changed cell contents")
    print(f"{mode}: dimensions verified, formula and blank preserved")


def compare(root, windows, driver=None):
    for axis in ("layout", "widths", "heights"):
        cell_output = None
        modes = (axis,) if axis == "layout" else (axis, axis + "-heading")
        for mode in modes:
            folder = root / mode
            check_edit(folder / "linux.xlsx", mode)
            dx, dy, after = check_displacement(folder, mode)
            if mode == "layout":
                check_edit(folder / "undo.xlsx", "layout-undo")
                check_edit(folder / "redo.xlsx", "layout")
            if driver:
                if mode == "layout":
                    undo = folder / "windows-undo"
                    subprocess.run([driver, windows.parent, folder / "source.xlsx", undo, "--layout-undo"],
                                   stdin=subprocess.DEVNULL, timeout=65, check=True)
                    check_edit(undo / "sales.xlsx", "layout-undo")
                    undo_pdf = undo / "printed.pdf"
                    subprocess.run([windows, "--portable-fonts", "--export-print",
                                    undo / "sales.xlsx", undo_pdf],
                                   stdin=subprocess.DEVNULL, timeout=60, check=True)
                    if pages(undo_pdf) != pages(folder / "undo.pdf"):
                        raise ValueError("Windows and Linux undo printed differently")
                target = folder / "windows-edit"
                subprocess.run([driver, windows.parent, folder / "source.xlsx", target, "--" + mode],
                               stdin=subprocess.DEVNULL, timeout=65, check=True)
                saved = target / "sales.xlsx"
                check_edit(saved, mode)
                pdf = target / "printed.pdf"
                subprocess.run([windows, "--portable-fonts", "--export-print", saved, pdf],
                               stdin=subprocess.DEVNULL, timeout=60, check=True)
                if pages(pdf) != [after]:
                    raise ValueError(f"{mode}: Windows and Linux edits printed differently")
            if cell_output is not None and after != cell_output:
                raise ValueError(f"{mode}: cell and heading menus printed differently")
            cell_output = after
            for stage, name in (("source", "windows-source.pdf"), ("linux", "windows.pdf")):
                output = folder / name
                if output.exists():
                    raise FileExistsError(output)
                subprocess.run([windows, "--portable-fonts", "--export-print",
                                folder / f"{stage}.xlsx", output], check=True,
                               stdin=subprocess.DEVNULL, timeout=60)
                if pages(output) != pages(folder / f"{stage}.pdf"):
                    raise ValueError(f"{mode} {stage}: Windows and Linux print commands differ")
            print(f"{mode}: E5 moved right {dx:.2f} pt, down {dy:.2f} pt, matching print commands")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("windows", type=Path)
    parser.add_argument("--driver", type=Path)
    args = parser.parse_args()
    compare(args.root, args.windows, args.driver)
