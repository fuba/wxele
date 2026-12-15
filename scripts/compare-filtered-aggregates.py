"""Recalculate saved 256-group filter edits with two desktop builds.

Pass a relative WSL folder containing the outputs of test-linux-auto-sum.sh
for fragmented-min, fragmented-max and fragmented-average (third argument),
then the Linux and Windows executables. No interactive desktop is required.
"""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile


def change_last_record(source, target, number):
    # Invalidate the saved answer. Only a live formula can produce the new value.
    changed = 0
    with zipfile.ZipFile(source) as src, zipfile.ZipFile(target, "x") as dest:
        for name in src.namelist():
            data = src.read(name)
            if name.startswith("xl/worksheets/") and name.endswith(".xml"):
                root = ET.fromstring(data)
                cells = {c.get("r"): c for c in root.findall(".//{*}sheetData/{*}row/{*}c")}
                if "B512" in cells:
                    result = cells["B512"]
                    if result.find("{*}f") is None:
                        raise ValueError(f"{source}: B512 is not a formula")
                    for value in result.findall("{*}v"):
                        result.remove(value)
                    last = cells["B511"]
                    last.clear()
                    last.set("r", "B511")
                    ET.SubElement(last, "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}v").text = str(number)
                    data = ET.tostring(root, encoding="utf-8")
                    changed += 1
            dest.writestr(name, data)
    if changed != 1:
        raise ValueError(f"{source}: expected one sheet with B512, got {changed}")


def check(book, binaries, expected, formula=None):
    for binary in binaries:
        raw = subprocess.check_output([binary, "--portable-fonts", "--inspect", book],
                                      stdin=subprocess.DEVNULL, timeout=60)
        cell = json.loads(raw)["content"]["Sheets"][0]["cells"]["B512"]
        if formula is None:
            formula = cell["input"]
        if not formula.startswith("=") or cell["input"] != formula or cell["value"] != str(expected):
            raise ValueError(f"{binary} {book}: expected {expected}, got {cell['value']}")
    print(book.name, expected, "matching formula and value")
    return formula


def compare(folder, binaries):
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        for mode, before, edit, after in [
            ("min", 10, -7, -7), ("max", -10, 7, 7), ("average", 11, 10, 10)
        ]:
            source = folder / f"fragmented-{mode}.xlsx"
            formula = check(source, binaries, before)
            edited = Path(temp) / f"edited-{mode}.xlsx"
            change_last_record(source, edited, edit)
            check(edited, binaries, after, formula)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("binaries", nargs=2)
    args = parser.parse_args()
    compare(args.folder, args.binaries)
