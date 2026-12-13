"""Run on Windows or WSL from the project root with a precompiled test driver."""
from pathlib import Path
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile


def verify(book, right, cleared=False):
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
    for ref, value in expected.items():
        if cells.get(ref) != value:
            raise ValueError(f"{book}: {ref} expected {value}, got {cells.get(ref)}")
    active = root.find(".//{*}selection").get("activeCell")
    if active != ("E3" if right else "B3"):
        raise ValueError(f"{book}: wrong active cell {active}")
    print(f"{book}: formulas, cached values and selection {active} verified", flush=True)


def main(driver, bundle, fixtures, output):
    output.mkdir()
    def run(source, name, *flags):
        destination = output / name
        subprocess.run([driver, bundle, source, destination, *flags], check=True,
                       stdin=subprocess.DEVNULL, timeout=65)
        return destination

    first = run(Path("examples/売上集計.xlsx"), "down", "--sales") / "sales.xlsx"
    verify(first, False)
    second = run(first, "right", "--sales-right") / "sales.xlsx"
    verify(second, True)
    verify(first, False)
    # The formula bar retains focus after Enter. Test navigation without reopening.
    chain = run(Path("examples/売上集計.xlsx"), "chain", "--sales-chain") / "sales.xlsx"
    verify(chain, True)
    clear = run(Path("examples/売上集計.xlsx"), "clear", "--sales-clear") / "sales.xlsx"
    verify(clear, True, cleared=True)
    images = set()
    for ext in ("xlsx", "xls", "docx", "doc", "pptx", "ppt"):
        source = fixtures / ("edited." + ext)
        data = (run(source, ext) / "view.png").read_bytes()
        if (not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) < 10000
                or min(struct.unpack(">II", data[16:24])) < 500):
            raise ValueError(f"{ext}: invalid window capture")
        images.add(data)
    if len(images) < 3:
        raise ValueError("Expected distinct spreadsheet, document and slide views")
    print("Six Windows GUI captures and four spreadsheet edits verified.")


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit("Usage: test-windows-isolated.py driver.exe bundle fixtures new-output-directory")
    main(*map(Path, sys.argv[1:]))
