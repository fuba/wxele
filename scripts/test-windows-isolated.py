"""Run on Windows or WSL from the project root with a precompiled test driver."""
from pathlib import Path
import argparse
import re
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile
from verify_sales_edit import verify
import table_sales_fixture
import bubble_blanks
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


def preview_fixture(path):
    # A4: wide enough to put the totals on page 2 in portrait only.
    with zipfile.ZipFile("examples/売上月報.xlsx") as source, zipfile.ZipFile(
        path, "x", zipfile.ZIP_DEFLATED
    ) as target:
        for part in source.namelist():
            data = source.read(part)
            if part == "xl/worksheets/wxele-sheet1.xml":
                data = re.sub(rb"<rowBreaks.*?</rowBreaks>", b"", data)
                data = data.replace(b'width="20"', b'width="35"')
            elif part == "xl/workbook.xml":
                data = data.replace(b"$D$31", b"$D$20")
            target.writestr(part, data)


def verify_preview(book, requires_second_page):
    with zipfile.ZipFile(book) as archive:
        sheet = ET.fromstring(archive.read("xl/worksheets/wxele-sheet1.xml"))
    options = sheet.find("{*}printOptions")
    setup = sheet.find("{*}pageSetup")
    if options is None or options.get("horizontalCentered") != "1":
        raise ValueError("preview centering was not saved")
    expected = "portrait" if requires_second_page else "landscape"
    if setup is None or setup.get("orientation") != expected:
        raise ValueError(f"{book}: expected {expected} after changing orientation")
    print(f"{book}: centering and {expected} preview verified")


def date_fixture(path):
    with zipfile.ZipFile("examples/日付と時刻.xlsx") as source, zipfile.ZipFile(
        path, "x", zipfile.ZIP_DEFLATED
    ) as target:
        for part in source.namelist():
            data = source.read(part)
            if part == "xl/styles.xml":
                part = "xl/format/cells.xml"
            elif part == "xl/_rels/workbook.xml.rels":
                data = data.replace(b'Target="styles.xml"', b'Target="format/cells.xml"')
            elif part == "[Content_Types].xml":
                data = data.replace(b'/xl/styles.xml', b'/xl/format/cells.xml')
            target.writestr(part, data)


def verify_date_edit(book, hide, percent=False):
    with zipfile.ZipFile(book) as archive:
        assert "xl/styles.xml" not in archive.namelist()
        sheet = ET.fromstring(archive.read("xl/worksheets/wxele-sheet1.xml"))
        styles = ET.fromstring(archive.read("xl/format/cells.xml"))
        links = ET.fromstring(archive.read("xl/_rels/workbook.xml.rels"))
    assert [link.get("Target") for link in links if link.get("Type", "").endswith("/styles")] == ["format/cells.xml"]
    cell = sheet.find(".//{*}c[@r='B3']")
    assert cell.findtext("{*}f") == "DATE(2024,1,1)"
    xf = styles.find("{*}cellXfs")[int(cell.get("s"))]
    formats = {num.get("numFmtId"): num.get("formatCode") for num in styles.findall("{*}numFmts/{*}numFmt")}
    number = xf.get("numFmtId")
    actual = formats.get(number, {"9": "0%"}.get(number))
    assert actual == ("0%" if percent else "yyyy/mm/dd"), (number, actual)
    font = styles.find("{*}fonts")[int(xf.get("fontId", "0"))]
    bold = font.find("{*}b")
    assert (bold is not None and bold.get("val", "1") not in ("0", "false")) == (not hide and not percent)
    rows = {int(r.get("r")) for r in sheet.findall(".//{*}row") if r.get("hidden") in ("1", "true")}
    columns = {i for col in sheet.findall(".//{*}col") if col.get("hidden") in ("1", "true")
               for i in range(int(col.get("min")), int(col.get("max"))+1)}
    assert rows == ({3, 4} if hide else set()), rows
    assert columns == ({2, 3} if hide else set()), columns
    print(f"{book}: date, bold, hidden rows and columns verified")


def main(driver, bundle, fixtures, output, mouse):
    output.mkdir()
    def run(source, name, *flags):
        destination = output / name
        subprocess.run([driver, bundle, source, destination, *flags], check=True,
                       stdin=subprocess.DEVNULL, timeout=65)
        return destination

    failures = []
    check_errors = (AssertionError, ValueError, OSError, subprocess.SubprocessError)
    dates = output / "dates.xlsx"
    date_fixture(dates)
    for mode in ("style-date", "hide-dimensions", "format-percent"):
        try:
            verify_date_edit(run(dates, mode, "--" + mode) / "sales.xlsx",
                             mode == "hide-dimensions", mode == "format-percent")
        except check_errors as error:
            failures.append(f"{mode}: {error}")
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
    # Check the actual plotted points as well as formula references and caches.
    fixture = Path(__file__).with_name("table_numeric_chart.py")
    for kind in ("scatter", "bubble"):
        try:
            source = output / f"{kind}-source.xlsx"
            table_sales_fixture.create(source, "append")
            subprocess.run([sys.executable, fixture, "create", source, kind, "append"],
                           check=True, stdin=subprocess.DEVNULL, timeout=30)
            saved = run(source, kind, "--table-append") / "sales.xlsx"
            pdf = saved.with_suffix(".pdf")
            subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print",
                            saved, pdf, "--chart", "1"],
                           check=True, stdin=subprocess.DEVNULL, timeout=60)
            subprocess.run([sys.executable, fixture, "verify", saved, kind, "append", pdf],
                           check=True, stdin=subprocess.DEVNULL, timeout=30)
        except check_errors as error:
            failures.append(f"{kind}: {error}")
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
        numeric = output / "bubble-blank-source.xlsx"
        blanks = output / "bubble-blanks.xlsx"
        table_sales_fixture.create(numeric, "sort")
        subprocess.run([sys.executable, fixture, "create", numeric, "bubble", "sort"],
                       check=True, stdin=subprocess.DEVNULL, timeout=30)
        bubble_blanks.create(numeric, blanks)
        for name, expected in (("original", 1), ("bubble-zero", 2), ("bubble-na", 3)):
            try:
                saved = blanks if expected == 1 else run(blanks, name, "--" + name) / "sales.xlsx"
                pdf = output / f"{name}.pdf"
                subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print",
                                saved, pdf, "--chart", "1"],
                               check=True, stdin=subprocess.DEVNULL, timeout=60)
                bubble_blanks.verify(saved, pdf, expected)
                if expected > 1:
                    with zipfile.ZipFile(saved) as archive:
                        xml = ET.fromstring(archive.read("xl/charts/wxele-chart0-0.xml"))
                    assert xml.find(".//{*}sizeRepresents").get("val") == "w"
                    assert xml.find(".//{*}showNegBubbles").get("val") == "1"
            except check_errors as error:
                failures.append(f"{name}: {error}")
        source = output / "preview.xlsx"
        preview_fixture(source)
        cases = ["preview-all", "preview-current", "preview-even", "preview-clear"]
        cases.extend(["preview-menu-even", "preview-menu-both", "preview-menu-from",
                      "preview-menu-through", "preview-menu-omit"])
        for name in cases:
            try:
                book = run(source, name, "--" + name) / "sales.xlsx"
                verify_preview(book, requires_second_page=name in (
                    "preview-current", "preview-even", "preview-menu-even", "preview-menu-from", "preview-menu-through"
                ))
            except check_errors as error:
                failures.append(f"{name}: {error}")
        for name in ("filter", "filter-click", "filter-header", "mouse", "reverse", "handle"):
            try:
                book = run(sample, name, "--sales-" + name) / "sales.xlsx"
                filtered = name.startswith("filter")
                verify(book, False, mouse=not filtered, filtered=filtered)
            except check_errors as error:
                failures.append(f"{name}: {error}")
    if failures:
        sys.exit("\n".join(failures))
    print("Six Windows GUI captures and twelve keyboard edits verified.")
    if mouse:
        print("Preview page menu, column filters, forward and reverse selection, fill handle and column resizing verified.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("driver", "bundle", "fixtures", "output"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--mouse", action="store_true", help="Also test synthetic mouse gestures")
    parser.add_argument("--preview-menu", dest="mouse", action="store_true",
                        help="Alias for --mouse, which now includes preview menus")
    main(**vars(parser.parse_args()))
