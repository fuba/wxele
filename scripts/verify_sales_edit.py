"""Validate the saved sales worksheet independently of the application."""
from pathlib import Path
import argparse
import xml.etree.ElementTree as ET
import zipfile


def verify(book, right, cleared=False, mouse=False, filtered=False):
    with zipfile.ZipFile(book) as archive:
        sheets = [part for part in archive.namelist()
                  if part.startswith("xl/worksheets/") and part.endswith(".xml")]
        if len(sheets) != 1:
            raise ValueError(f"{book}: expected one worksheet")
        root = ET.fromstring(archive.read(sheets[0]))
    cells = {cell.get("r"): (cell.findtext("{*}f"), cell.findtext("{*}v"))
             for cell in root.findall(".//{*}c")}
    expected = {"B2": (None, "7"), "B3": (None, "7"), "D2": ("B2*C2", "8400"),
                "D3": ("B3*C3", "5600"), "D5": ("SUM(D2:D4)", "19000")}
    if filtered or mouse:
        for ref, label in {"A1": "商品", "B1": "数量", "A4": "Tiếng Việt"}.items():
            cell = root.find(f".//{{*}}c[@r='{ref}']")
            if cell is None or "".join(cell.itertext()) != label:
                raise ValueError(f"{book}: expected {label!r} in {ref}")
    if filtered:
        # Hidden rows still contribute to SUM.
        expected = {"B2": (None, "3"), "B3": (None, "5"), "B4": (None, "7"),
                    "D2": ("B2*C2", "3600"), "D3": ("B3*C3", "4000"),
                    "D4": ("B4*C4", "17500"), "B5": ("SUM(B2:B4)", "15"),
                    "D5": ("SUM(D2:D4)", "25100")}
    if right:
        expected["E3"] = ("C3*D3", "4480000")
    elif "E3" in cells:
        raise ValueError(f"{book}: unexpected fill before Ctrl+R")
    if cleared:
        del expected["B3"]
        if cells.get("B3", (None, None)) != (None, None):
            raise ValueError(f"{book}: B3 was not cleared")
        expected.update({"D3": ("B3*C3", "0"), "D5": ("SUM(D2:D4)", "13400"),
                         "E3": ("C3*D3", "0")})
    if mouse:
        selection = root.find(".//{*}selection").attrib
        print(f"{book}: {selection}, quantities {[cells.get(ref) for ref in ('B2', 'B3', 'B4')]}", flush=True)
        expected.update({"B4": (None, "7"), "B5": ("SUM(B2:B4)", "21"), "D4": ("B4*C4", "17500"),
                         "D5": ("SUM(D2:D4)", "31500")})
        if selection.get("sqref") != "B2:B4":
            raise ValueError(f"{book}: drag did not select B2:B4")
        widths = {c.get("min"): float(c.get("width")) for c in root.findall(".//{*}col")}
        # The fixture starts at 29.76 character units. Dragging 40 logical pixels
        # adds 40/7 units. Allow one pixel of DPI rounding on the moving edge.
        if abs(widths.get("1", 0) - 35.47619) > 0.2 or abs(widths.get("2", 0) - 12.61905) > 0.01:
            raise ValueError(f"{book}: unexpected column widths {widths}")
    for ref, value in expected.items():
        if cells.get(ref) != value:
            raise ValueError(f"{book}: {ref} expected {value}, got {cells.get(ref)}")
    active = root.find(".//{*}selection").get("activeCell")
    if active != ("B4" if filtered else "B2" if mouse else "E3" if right else "B3"):
        raise ValueError(f"{book}: wrong active cell {active}")
    print(f"{book}: formulas, cached values and selection {active} verified", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("book", type=Path)
    parser.add_argument("--filtered", action="store_true")
    args = parser.parse_args()
    verify(args.book, False, mouse=not args.filtered, filtered=args.filtered)
