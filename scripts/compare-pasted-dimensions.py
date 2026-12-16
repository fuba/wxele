"""Compare PDF layout before and after pasting dimensions in the Linux GUI.

Run test-linux-range-drag.sh <linux-binary> <mode> <root>/<mode> for widths,
widths-heading, heights and heights-heading first. Use checkout-relative WSL
paths for the Windows executable and root. Pass --driver with the isolated driver to
also perform all four edits on Windows with a private clipboard.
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
    if abs(dx - expected[0]) > .01 or abs(dy - expected[1]) > .01:
        raise ValueError(f"{mode}: unexpected E5 displacement {dx}, {dy}")
    return dx, dy, after


def check_edit(path, mode):
    with zipfile.ZipFile(path) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        if mode == "layout":
            styles = ET.fromstring(book.read("xl/styles.xml"))
    rows = mode.startswith("heights")
    selection = sheet.find(".//{*}selection").get("sqref")
    if mode.endswith("-heading") and selection != ("A3:XFD3" if rows else "C1:C1048576"):
        raise ValueError(f"{path}: expected whole heading selection, got {selection}")
    if rows:
        sizes = {int(r.get("r")): float(r.get("ht")) for r in sheet.findall("./{*}sheetData/{*}row")
                 if r.get("customHeight") in ("1", "true")}
        expected = {1: 30, 2: 21, 3: 30, 4: 21}
        address, formula, blank = "A3", "A1+A2", "A4"
    else:
        sizes = {i: float(c.get("width")) for c in sheet.findall("./{*}cols/{*}col")
                 for i in range(int(c.get("min")), int(c.get("max")) + 1)}
        expected = {1: 21, 2: 9, 3: 21, 4: 9}
        address, formula, blank = "C1", "B1+1", "D1"
    if mode == "layout":
        heights = {int(r.get("r")): float(r.get("ht")) for r in sheet.findall("./{*}sheetData/{*}row")
                   if r.get("customHeight") in ("1", "true")}
        if heights != {1: 30, 2: 21, 3: 30, 4: 21}:
            raise ValueError(f"Unexpected row heights {heights}")
        address, formula, blank = "C3", "A1+A2", "D4"
        for cell in ("A1", "C3"):
            xf = int(sheet.find(f".//{{*}}c[@r='{cell}']").get("s", "0"))
            font = int(styles.find("{*}cellXfs")[xf].get("fontId", "0"))
            bold = styles.find("{*}fonts")[font].find("{*}b")
            if bold is None or bold.get("val") in ("0", "false"):
                raise ValueError(f"{cell} lost bold formatting")
    if sizes != expected:
        raise ValueError(f"{path}: unexpected sizes {sizes}")
    if (sheet.findtext(f".//{{*}}c[@r='{address}']/{{*}}f") != formula
            or sheet.find(f".//{{*}}c[@r='{blank}']") is not None):
        raise ValueError(f"{path}: paste changed cell contents")
    print(f"{mode}: {sizes}, formula and blank preserved")


def compare(root, windows, driver=None):
    for axis in ("widths", "heights"):
        cell_output = None
        for mode in (axis, axis + "-heading"):
            folder = root / mode
            check_edit(folder / "linux.xlsx", mode)
            dx, dy, after = check_displacement(folder, mode)
            if driver:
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
