"""Run on Windows or WSL from the project root with a precompiled test driver."""
from pathlib import Path
import argparse
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile
from verify_sales_edit import verify
import table_sales_fixture
import saved_filter_fixture


def verify_line_break(book):
    with zipfile.ZipFile(book) as archive:
        sheet, = [part for part in archive.namelist()
                  if part.startswith("xl/worksheets/") and part.endswith(".xml")]
        root = ET.fromstring(archive.read(sheet))
        styles = ET.fromstring(archive.read("xl/styles.xml"))
    cell = root.find(".//{*}c[@r='A2']")
    if cell is None:
        raise ValueError("missing product name")
    value = "".join(t.text or "" for t in cell.iterfind(".//{*}t"))
    if value != "日本語\n🦀":
        raise ValueError(f"unexpected multiline product name {value!r}")
    rows = {r.get("r"): float(r.get("ht", "0")) for r in root.findall(".//{*}row")}
    if rows.get("2", 0) <= max(24, rows.get("3", 0)):
        raise ValueError(f"unexpected row heights {rows}")
    formats = styles.findall("{*}cellXfs/{*}xf")
    index = int(cell.get("s", "0"))
    if not 0 <= index < len(formats) or not any(
        a.get("wrapText") in ("1", "true") for a in formats[index].findall("{*}alignment")
    ):
        raise ValueError("missing text wrapping on A2")
    print(f"{book}: Alt+Enter, Japanese and emoji, wrap and row height verified")


def main(driver, bundle, fixtures, output, mouse):
    output.mkdir()
    def run(source, name, *flags):
        destination = output / name
        subprocess.run([driver, bundle, source, destination, *flags], check=True,
                       stdin=subprocess.DEVNULL, timeout=65)
        return destination

    failures = []
    check_errors = (AssertionError, ValueError, OSError, subprocess.SubprocessError)
    sample = Path("examples/売上集計.xlsx")
    try:
        first = run(sample, "down", "--sales") / "sales.xlsx"
        verify(first, False)
        second = run(first, "right", "--sales-right") / "sales.xlsx"
        verify(second, True)
        verify(first, False)
    except check_errors as error:
        failures.append(f"down/right: {error}")

    try:
        verify_line_break(run(sample, "line-break", "--line-break") / "sales.xlsx")
    except check_errors as error:
        failures.append(f"line-break: {error}")

    # Keep exercising independent workflows if one simulated gesture is missed.
    for name in ("chain", "clear"):
        try:
            book = run(sample, name, "--sales-" + name) / "sales.xlsx"
            verify(book, True, cleared=name == "clear")
        except check_errors as error:
            failures.append(f"{name}: {error}")
    table = output / "table-source.xlsx"
    table_sales_fixture.create(table, "append")
    try:
        appended = run(table, "table", "--table-append") / "sales.xlsx"
        table_sales_fixture.verify(appended, "append")
    except check_errors as error:
        failures.append(f"table: {error}")
    try:
        filtered = run(sample, "filter-key", "--sales-filter-key") / "sales.xlsx"
        verify(filtered, False, filtered=True)
    except check_errors as error:
        failures.append(f"keyboard filter: {error}")
    try:
        source = output / "filtered.xlsx"
        saved_filter_fixture.create(source, tail=True)
        subtotal = run(source, "subtotal", "--sales-subtotal") / "sales.xlsx"
        saved_filter_fixture.verify(subtotal, tail=True)
    except check_errors as error:
        failures.append(f"AutoSum: {error}")
    try:
        source = output / "clear-source.xlsx"
        saved_filter_fixture.create(source, tail=False)
        cleared = run(source, "filter-clear", "--sales-filter-clear") / "sales.xlsx"
        saved_filter_fixture.verify(cleared, tail=False, cleared=True)
    except check_errors as error:
        failures.append(f"filtered clear: {error}")
    try:
        source = output / "fill-source.xlsx"
        saved_filter_fixture.create(source, tail=False)
        filled = run(source, "filter-fill", "--sales-filter-fill") / "sales.xlsx"
        saved_filter_fixture.verify(filled, tail=False, filled=True)
    except check_errors as error:
        failures.append(f"filtered fill: {error}")
    images = set()
    for ext in ("xlsx", "xls", "docx", "doc", "pptx", "ppt"):
        source = fixtures / ("edited." + ext)
        try:
            data = (run(source, ext) / "view.png").read_bytes()
            if (not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) < 10000
                    or min(struct.unpack(">II", data[16:24])) < 500):
                raise ValueError(f"{ext}: invalid window capture")
            images.add(data)
        except check_errors as error:
            failures.append(f"{ext}: {error}")
    if len(images) < 3:
        failures.append("Expected distinct spreadsheet, document and slide views")
    if mouse:
        for name in ("filter", "filter-click", "filter-header", "mouse", "reverse", "handle"):
            try:
                book = run(sample, name, "--sales-" + name) / "sales.xlsx"
                filtered = name.startswith("filter")
                verify(book, False, mouse=not filtered, filtered=filtered)
            except check_errors as error:
                failures.append(f"{name}: {error}")
    if failures:
        sys.exit("\n".join(failures))
    print("Six Windows GUI captures and ten keyboard edits verified.")
    if mouse:
        print("Column filters, forward and reverse selection, fill handle and column resizing verified.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("driver", "bundle", "fixtures", "output"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--mouse", action="store_true", help="Also test synthetic mouse gestures")
    main(**vars(parser.parse_args()))
