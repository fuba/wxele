"""Run on Windows or WSL from the project root with a precompiled test driver."""
from pathlib import Path
import argparse
import json
import runpy
import re
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile
from verify_sales_edit import verify
import table_sales_fixture
import table_combo_chart
import bubble_blanks
import saved_filter_fixture
import filtered_sort_fixture
import grid_links_fixture
import roster_fixture
import chart_columns_fixture
import protected_sheet
import column_filter_fixture


def verify_merged_entry(bundle, source, saved, formula):
    binary = bundle / "wxele.exe"

    def inspect(path):
        data = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                       stdin=subprocess.DEVNULL, timeout=60)
        return json.loads(data)["content"]["Sheets"][0]

    before, after = inspect(source), inspect(saved)
    targets = {f"{col}{row}" for col in "AE" for row in range(3, 8)}
    if source.suffix == ".xlsx":
        targets.add("C4")
    expected = {ref: cell["input"] for ref, cell in before["cells"].items() if cell["input"]}
    actual = {ref: cell["input"] for ref, cell in after["cells"].items() if cell["input"]}
    printed = []
    for ref in sorted(targets, key=lambda addr: (int(addr[1:]), addr[0])):
        value = "7"
        if formula:
            relative = ref[0] + str(int(ref[1:]) + 10)
            expr = actual.get(ref, "").upper()
            if expr not in (f"={relative}*2", f"=({relative}*2)"):
                raise ValueError(f"{saved}: expected ={relative}*2 at {ref}, got {expr}")
            expected[ref] = actual[ref]
            value = str(2 * int(before["cells"][relative]["value"] or "0"))
        else:
            expected[ref] = value
        if after["cells"].get(ref, {}).get("value") != value:
            raise ValueError(f"{saved}: expected {value} at {ref}")
        printed.append(value)
    if expected != actual:
        diff = sorted(ref for ref in expected.keys() | actual.keys() if expected.get(ref) != actual.get(ref))
        raise ValueError(f"{saved}: unexpected edits or missing fields at {diff[:20]}")
    for ref in targets:
        if ref in before["cells"] and before["cells"][ref]["style"] != after["cells"][ref]["style"]:
            raise ValueError(f"{saved}: changed style at {ref}")
    if sorted(before["merges"]) != sorted(after["merges"]) or after["cells"]["C9"]["value"] != "143000":
        raise ValueError(f"{saved}: changed merges or total")
    pdf = saved.with_suffix(".pdf")
    subprocess.run([binary, "--portable-fonts", "--export-print", saved, pdf],
                   check=True, stdin=subprocess.DEVNULL, timeout=60)
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    ops = list(commands(pdf))
    if sum(isinstance(op, tuple) and op[0] == "page" for op in ops) != 1 or ops[1] != b"0 0 595.28 841.89":
        raise ValueError(f"{saved}: expected a single A4 page")
    text = "".join(op for op in ops if isinstance(op, str))
    if "2026-001" + "".join(printed) + "お見積金額（税込）¥143,000" not in text:
        raise ValueError(f"{saved}: printed header values or total do not match")
    print(f"{saved}: {len(targets)} merged fields, source expressions, styles and A4 verified")


def verify_estimate(bundle, source, saved):
    binary = bundle / "wxele.exe"

    def inspect(path):
        data = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                       stdin=subprocess.DEVNULL, timeout=60)
        return json.loads(data)["content"]["Sheets"][0]

    before, after = inspect(source), inspect(saved)
    for field in ("print", "merges", "widths", "heights", "hidden_rows", "hidden_columns"):
        if before[field] != after[field]:
            raise ValueError(f"{saved}: changed {field}")
    if before["cells"].keys() != after["cells"].keys():
        raise ValueError(f"{saved}: changed cell set")
    edits = {"C14": "6", "E14": "12000"}
    for ref, cell in before["cells"].items():
        new = after["cells"][ref]
        if new["input"] != edits.get(ref, cell["input"]) or new["style"] != cell["style"]:
            raise ValueError(f"{saved}: unexpected content or style at {ref}")
    for ref, value in {"F14": "72000", "F23": "142000", "F24": "14200",
                       "F25": "156200", "C9": "156200"}.items():
        if after["cells"][ref]["value"] != value:
            raise ValueError(f"{saved}: expected {value} in {ref}")
    pdf = saved.with_suffix(".pdf")
    subprocess.run([binary, "--portable-fonts", "--export-print", saved, pdf],
                   check=True, stdin=subprocess.DEVNULL, timeout=60)
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    ops = list(commands(pdf))
    text = "".join(op for op in ops if isinstance(op, str))
    if (sum(isinstance(op, tuple) and op[0] == "page" for op in ops) != 1
            or ops[1] != b"0 0 595.28 841.89" or "¥156,200" not in text):
        raise ValueError(f"{pdf}: expected one A4 page and updated total")
    print(f"{saved}: recalculated total, styles, formulas and A4 print verified")
    return text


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
                data = data.replace("日付".encode(), b"111").replace("金額".encode(), b"999")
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


def verify_protected_and_filters(run, bundle, output):
    failures = []
    check_errors = (AssertionError, ValueError, OSError, subprocess.SubprocessError, KeyError, AttributeError)
    for mode in ("protected", "protected-format"):
        try:
            source = output / (mode + ".xlsx")
            protected_sheet.create(source, mode == "protected-format")
            saved = run(source, mode, "--protected") / "sales.xlsx"
            data = subprocess.check_output([bundle / "wxele.exe", "--portable-fonts", "--inspect", saved],
                                           stdin=subprocess.DEVNULL, timeout=60)
            cells = json.loads(data)["content"]["Sheets"][0]["cells"]
            protected_sheet.verify(saved, cells)
            for address in ("A1", "B1"):
                assert cells[address]["style"].get("bold", False) == (mode == "protected-format"), address
            pdf = saved.with_suffix(".pdf")
            subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print", saved, pdf],
                           stdin=subprocess.DEVNULL, timeout=60, check=True)
            protected_sheet.verify_print(pdf)
        except check_errors as error:
            failures.append(f"{mode}: {error}")
    for mode in ("save-sheet", "save-table", "save-report", "save-report-table", "save-report-blank"):
        try:
            source = output / (mode + ".xlsx")
            column_filter_fixture.create(source, mode)
            flag = {"save-table": "--save-table", "save-report-blank": "--save-blank"}.get(mode, "--save-sheet")
            saved = run(source, mode, flag) / "sales.xlsx"
            pdf = saved.with_suffix(".pdf")
            subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print", saved, pdf],
                           stdin=subprocess.DEVNULL, timeout=60, check=True)
            column_filter_fixture.verify(saved, mode, pdf)
        except check_errors as error:
            failures.append(f"{mode}: {error}")
    return failures


def verify_table_charts(run, bundle, output):
    failures = []
    check_errors = (AssertionError, ValueError, OSError, subprocess.SubprocessError, KeyError, AttributeError)
    for categories in ("combo", "hierarchy", "ordinal"):
        try:
            source = output / f"{categories}-source.xlsx"
            table_sales_fixture.create(source, "append")
            table_combo_chart.create(source, categories)
            saved = run(source, categories, "--table-append") / "sales.xlsx"
            pdf = saved.with_suffix(".pdf")
            subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print",
                            saved, pdf, "--chart", "1"],
                           check=True, stdin=subprocess.DEVNULL, timeout=60)
            table_combo_chart.verify(saved, "append", pdf, categories)
        except check_errors as error:
            failures.append(f"{categories}: {error}")
    return failures


def main(driver, bundle, fixtures, output, mouse, merged_entry_only=False, filtered_sort_only=False,
         word_history_only=False, grid_links_only=False, roster_only=False,
         chart_columns_only=False, print_breaks_only=False, filtered_cut_only=False, visible_paste_only=False, forms_only=False, validation_only=False, word_styles_only=False):
    output.mkdir()
    def run(source, name, *flags):
        destination = output / name
        subprocess.run([driver, bundle, source, destination, *flags], check=True,
                       stdin=subprocess.DEVNULL, timeout=65)
        return destination

    if word_styles_only:
        source = bundle / "examples" / "案内状.docx"
        saved = run(source, "word-styles", "--word-styles") / "notice.docx"

        def paragraphs(path):
            with zipfile.ZipFile(path) as archive:
                return ET.fromstring(archive.read("word/document.xml")).findall("./{*}body/{*}p")

        expected = ["".join(p.itertext()) for p in paragraphs(source)]
        expected.insert(5, "23")
        ps = paragraphs(saved)
        actual = ["".join(p.itertext()) for p in ps]
        assert actual == expected, actual[:7]
        val = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}val"
        for i, style in [(4, "Heading1"), (5, "Normal")]:
            prop = ps[i].find("./{*}pPr/{*}pStyle")
            assert prop is not None and prop.get(val) == style, ET.tostring(ps[i])
        pdf = saved.with_suffix(".pdf")
        subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print", saved, pdf],
                       check=True, stdin=subprocess.DEVNULL, timeout=60)
        data = pdf.read_bytes()
        for i in (4, 5):
            bookmark = b"/Title <FEFF" + actual[i].encode("utf-16-be").hex().upper().encode() + b">"
            assert (bookmark in data) == (i == 4), actual[i]
        print("DOCX: named heading, following body style and PDF bookmark verified")
        return

    if validation_only:
        binary = bundle / "wxele.exe"
        for ext in ("xlsx", "xls"):
            source = bundle / "examples" / f"見積書.{ext}"
            for step in ("create", "reuse"):
                saved = run(source, f"{step}-{ext}", "--dv-" + step) / f"estimate.{ext}"
                raw = subprocess.check_output([binary, "--portable-fonts", "--inspect", saved],
                                              stdin=subprocess.DEVNULL, timeout=30)
                sheet = json.loads(raw)["content"]["Sheets"][0]
                cells = sheet["cells"]
                if ext == "xls":
                    _, rule = sheet["xls_validation"]
                    start = 29 if step == "create" else 30
                    assert rule[-10:] == [1, 0, start, 0, 30, 0, 6, 0, 6, 0], rule[-10:]
                print(ext, step, {k: cells.get(k, {}).get("value") for k in ("G30", "G31")})
                assert cells["G30"]["value"] == "8"
                if step == "reuse":
                    assert cells["G31"]["value"] == "6"
                if ext == "xlsx":
                    with zipfile.ZipFile(saved) as archive:
                        refs = [rule.get("sqref") for name in archive.namelist()
                                if name.startswith("xl/worksheets/") and name.endswith(".xml")
                                for rule in ET.fromstring(archive.read(name)).findall(".//{*}dataValidation")
                                if rule.findtext("{*}formula1") == '"6,8"']
                    assert refs == (["G30:G31"] if step == "create" else ["G31:G31"]), refs
                source = saved
        return
    if forms_only:
        binary = bundle / "wxele.exe"
        def inspect_form(path):
            raw = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                          stdin=subprocess.DEVNULL, timeout=30)
            return json.loads(raw)["content"]["Sheets"][0]

        source = output / "protected.xlsx"
        protected_sheet.create(source, vertical=True)
        saved = run(source, "entry", "--form-entry") / "sales.xlsx"
        cells = inspect_form(saved)["cells"]
        print({k: c["input"] for k, c in cells.items()})
        protected_sheet.verify(saved, cells)
        assert cells["A3"]["input"] == "4" and "A2" not in cells
        for ext in ("xlsx", "xls"):
            source = bundle / "examples" / f"見積書.{ext}"
            saved = run(source, "form-" + ext, "--form-author") / f"estimate.{ext}"
            sheet = inspect_form(saved)
            cells = sheet["cells"]
            print(ext, sheet.get("sheet_protection"), cells["C14"]["value"], cells["F14"]["value"])
            assert sheet["sheet_protection"] == [1, 1, 1, 0]
            assert cells["C14"]["style"]["unlocked"] and cells["C14"]["value"] == "6"
            assert cells["F14"]["style"]["formula_hidden"] and cells["F14"]["value"] == "90000"
        return
    if visible_paste_only:
        pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
        binary = bundle / "wxele.exe"

        def inspect_visible(path):
            with zipfile.ZipFile(path) as archive:
                parts = [name for name in archive.namelist()
                         if name.startswith("xl/worksheets/") and name.endswith(".xml")]
                if len(parts) != 1:
                    raise ValueError(f"{path}: expected a single worksheet")
                xml = ET.fromstring(archive.read(parts[0]))
            hidden_rows = [r.get("r") for r in xml.findall(".//{*}row") if r.get("hidden") in ("1", "true")]
            hidden_cols = [(c.get("min"), c.get("max")) for c in xml.findall(".//{*}col")
                           if c.get("hidden") in ("1", "true")]
            if hidden_rows != ["4"] or hidden_cols != [("2", "2"), ("5", "5")]:
                raise ValueError(f"{path}: unexpected hidden rows/columns {hidden_rows}, {hidden_cols}")
            model = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                            stdin=subprocess.DEVNULL, timeout=60)
            sheet = json.loads(model)["content"]["Sheets"][0]
            return {key: (cell["input"], cell["value"], cell["style"]["bold"])
                    for key, cell in sheet["cells"].items() if cell["input"]}

        for mode in ("visible-full", "visible-formulas"):
            ref = fixtures / mode
            folder = run(ref / "source.xlsx", mode, "--" + mode)
            saved = folder / "sales.xlsx"
            actual = inspect_visible(saved)
            expected = inspect_visible(ref / "result.xlsx")
            if actual != expected or actual["F5"] != ("=D5*2", "46", mode == "visible-full"):
                raise ValueError(f"{mode}: {actual} differs from {expected}")
            pdf = folder / "sales.pdf"
            subprocess.run([binary, "--portable-fonts", "--export-print", saved, pdf, "--locale", "ja-JP"],
                           check=True, stdin=subprocess.DEVNULL, timeout=60)
            printed = pages(pdf)
            if not printed or printed != pages(ref / "result.pdf"):
                raise ValueError(f"{mode}: printed pages differ")
            print(f"{mode}: pasted cells, skipped cells, formulas, bold and print commands match")
        return

    if filtered_cut_only:
        source = output / "filtered.xlsx"
        saved_filter_fixture.create(source, False)
        folder = run(source, "cut", "--filtered-cut")
        saved_filter_fixture.verify(folder / "sales.xlsx", False, cut=True)
        return

    if print_breaks_only:
        checks = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))
        binary = bundle / "wxele.exe"
        for ext in ("xlsx", "xls"):
            source = fixtures / f"break-{ext}" / f"removed.{ext}"
            for size in ("short", "tall"):
                for mode, stage in (("titles", "titles"), ("breaks", "trailing")):
                    folder = run(source, f"{stage}-{size}-{ext}", f"--{mode}-{size}")
                    saved = folder / f"estimate.{ext}"
                    data = subprocess.check_output([binary, "--portable-fonts", "--inspect", saved],
                                                   stdin=subprocess.DEVNULL, timeout=60)
                    settings = json.loads(data)["content"]["Sheets"][0]["print"]
                    pdf = saved.with_suffix(".pdf")
                    subprocess.run([binary, "--portable-fonts", "--export-print", saved, pdf, "--locale", "ja-JP"],
                                   check=True, stdin=subprocess.DEVNULL, timeout=60)
                    checks["verify_break_pages"](settings, pdf, stage)
        return

    if chart_columns_only:
        source = output / "columns.xlsx"
        chart_columns_fixture.create(source)
        for mode in ("headers", "raw", "plain"):
            saved = run(source, mode, "--chart-" + mode) / "sales.xlsx"
            pdf = saved.with_suffix(".pdf")
            subprocess.run([bundle / "wxele.exe", "--portable-fonts", "--export-print", saved, pdf],
                           check=True, stdin=subprocess.DEVNULL, timeout=60)
            chart_columns_fixture.verify(saved, pdf, mode)
        return

    failures = []
    check_errors = (AssertionError, ValueError, OSError, subprocess.SubprocessError)
    if not any((merged_entry_only, filtered_sort_only, word_history_only, grid_links_only)):
        source = output / "roster.xlsx"
        roster_fixture.create(source, stale=True)
        for mode in ("roster-short", "roster-tall"):
            try:
                saved = run(source, mode, "--" + mode) / "sales.xlsx"
                roster_fixture.verify(bundle / "wxele.exe", saved)
            except check_errors as error:
                failures.append(f"{mode}: {error}")
    if roster_only:
        if failures:
            sys.exit("\n".join(failures))
        return
    if not any((merged_entry_only, filtered_sort_only, word_history_only)):
        try:
            source = output / "links.xlsx"
            grid_links_fixture.create(source)
            saved = run(source, "grid-links", "--grid-links") / "sales.xlsx"
            grid_links_fixture.verify(bundle / "wxele.exe", saved)
        except check_errors as error:
            failures.append(f"grid-links: {error}")
    if grid_links_only:
        if failures:
            sys.exit("\n".join(failures))
        return
    if not merged_entry_only and not filtered_sort_only:
        def body(path):
            raw = subprocess.check_output([bundle / "wxele.exe", "--portable-fonts", "--inspect", path],
                                          stdin=subprocess.DEVNULL, timeout=30)
            return [p["text"] for p in json.loads(raw)["content"]["Text"]]

        for ext in ("docx", "doc"):
            try:
                source = bundle / "examples" / f"案内状.{ext}"
                expected = body(source)
                assert expected[1] == "お取引先各位", expected[:3]
                expected[1] = "23"
                saved = run(source, "word-history-" + ext, "--word-history") / f"notice.{ext}"
                actual = body(saved)
                assert actual == expected, actual[:4]
                print(f"{ext}: restored selection and caret after undo/redo")
            except check_errors as error:
                failures.append(f"word-history-{ext}: {error}")
    if word_history_only:
        if failures:
            sys.exit("\n".join(failures))
        return
    if not merged_entry_only:
        for mode in ("saved-filter", "cleared-unique"):
            try:
                source = output / (mode + ".xlsx")
                filtered_sort_fixture.create(source, mode)
                saved = run(source, mode, "--" + mode) / "sales.xlsx"
                filtered_sort_fixture.verify(saved, mode)
            except check_errors as error:
                failures.append(f"{mode}: {error}")
    if filtered_sort_only:
        if failures:
            sys.exit("\n".join(failures))
        return
    for ext in ("xlsx", "xls"):
        source = bundle / "examples" / f"見積書.{ext}"
        for mode in ("merged-entry", "merged-formula"):
            try:
                name = "merged-" + ext if mode == "merged-entry" else mode + "-" + ext
                saved = run(source, name, "--" + mode) / f"estimate.{ext}"
                verify_merged_entry(bundle, source, saved, mode == "merged-formula")
            except check_errors as error:
                failures.append(f"{mode} {ext}: {error}")
    if merged_entry_only:
        if failures:
            raise SystemExit("\n".join(failures))
        return
    failures.extend(verify_protected_and_filters(run, bundle, output))
    estimate_text = {}
    for ext in ("xlsx", "xls"):
        source = bundle / "examples" / f"見積書.{ext}"
        try:
            saved = run(source, "estimate-" + ext, "--estimate") / f"estimate.{ext}"
            estimate_text[ext] = verify_estimate(bundle, source, saved)
        except check_errors as error:
            failures.append(f"estimate {ext}: {error}")
    if len(set(estimate_text.values())) > 1:
        failures.append("The repriced XLS and XLSX estimates print different text")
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
    failures.extend(verify_table_charts(run, bundle, output))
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
                    for tag, value in (("sizeRepresents", "w"), ("showNegBubbles", "1")):
                        node = xml.find(f".//{{*}}{tag}")
                        actual = node.get("val") if node is not None else None
                        if actual != value:
                            raise ValueError(f"{saved}: expected {tag}={value}, found {actual!r}")
            except check_errors as error:
                failures.append(f"{name}: {error}")
        source = output / "preview.xlsx"
        preview_fixture(source)
        cases = ["preview-match", "preview-exclude", "preview-address", "preview-all", "preview-current", "preview-even", "preview-clear"]
        cases.extend(["preview-menu-even", "preview-menu-both", "preview-menu-from",
                      "preview-menu-through", "preview-menu-omit"])
        for name in cases:
            try:
                book = run(source, name, "--" + name) / "sales.xlsx"
                verify_preview(book, requires_second_page=name in (
                    "preview-match", "preview-exclude", "preview-address", "preview-current", "preview-even", "preview-menu-even", "preview-menu-from", "preview-menu-through"
                ))
            except check_errors as error:
                failures.append(f"{name}: {error}")
        for name in ("filter", "filter-click", "filter-header", "mouse", "mouse-buttons", "reverse", "handle",
                     "mouse-compact", "reverse-compact", "handle-compact"):
            try:
                book = run(sample, name, "--sales-" + name) / "sales.xlsx"
                filtered = name.startswith("filter")
                verify(book, False, mouse=not filtered, filtered=filtered)
            except check_errors as error:
                failures.append(f"{name}: {error}")
    if failures:
        sys.exit("\n".join(failures))
    print("Six Windows GUI captures, keyboard edits and both estimate formats verified.")
    if mouse:
        print("Preview page menu, column filters, forward and reverse selection, fill handle and column resizing verified at default and compact sizes.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("driver", "bundle", "fixtures", "output"):
        parser.add_argument(arg, type=Path)
    subset = parser.add_mutually_exclusive_group()
    subset.add_argument("--print-breaks-only", action="store_true", help="Use Linux break-xls and break-xlsx fixtures")
    subset.add_argument("--chart-columns-only", action="store_true", help="Check Ctrl-drag chart sources and legends")
    subset.add_argument("--roster-only", action="store_true", help="Check phonetic sorting in both ribbon layouts")
    subset.add_argument("--validation-only", action="store_true", help="Create and partially clear dropdown rules")
    subset.add_argument("--forms-only", action="store_true", help="Create protected estimates and fill a protected form")
    subset.add_argument("--grid-links-only", action="store_true", help="Check named links and F8 selection")
    subset.add_argument("--word-styles-only", action="store_true", help="Check heading and following style")
    subset.add_argument("--word-history-only", action="store_true", help="Only check Word undo and redo")
    subset.add_argument("--visible-paste-only", action="store_true", help="Replay visible selection pastes")
    subset.add_argument("--filtered-cut-only", action="store_true", help="Cut across hidden records")
    subset.add_argument("--filtered-sort-only", action="store_true", help="Only check AutoFilter sorting and duplicate removal")
    subset.add_argument("--merged-entry-only", action="store_true", help="Only check merged estimate fields")
    parser.add_argument("--mouse", action="store_true", help="Also test synthetic mouse gestures")
    parser.add_argument("--preview-menu", dest="mouse", action="store_true",
                        help="Alias for --mouse, which now includes preview menus")
    main(**vars(parser.parse_args()))
