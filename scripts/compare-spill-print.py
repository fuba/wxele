"""Verify XLSX spill extents, cached values and print outputs after GUI edits."""
from pathlib import Path
import runpy
import subprocess
import sys
import zipfile
from xml.etree import ElementTree as ET

pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
area = "_xlfn.ANCHORARRAY('売上集計'!$G$2)"
sales = [("東京", 400), ("서울", 300), ("中文", 200), ("Việt", 100)]


chart_area = "'売上集計'!$G$1:$N$16"


def create_chart(book):
    """Use a chart with stale caches to ensure the saved series are rebuilt."""
    source = Path(__file__).resolve().parents[1] / "examples/グラフ配置.xlsx"
    with zipfile.ZipFile(source) as src, zipfile.ZipFile(book, "x") as out:
        for part in src.namelist():
            data = src.read(part)
            if part == "xl/workbook.xml":
                names = f'<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">{chart_area}</definedName>'
                for col in (1, 2):
                    names += (f'<definedName name="_wxele_chart_0_{col}" localSheetId="0" hidden="1">'
                              f'INDEX({area},0,{col})</definedName>')
                data = data.replace(b"</sheets>", b"</sheets>" + (names + "</definedNames>").encode())
            elif part == "xl/worksheets/wxele-sheet1.xml":
                rows = []
                for r, i in enumerate((2, 0, 3, 1), 3):
                    label, amount = sales[i]
                    rows.append(f'<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>{label}</t></is></c>'
                                f'<c r="B{r}"><v>{amount}</v></c></row>')
                data = f"""<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>
<sheetFormatPr defaultColWidth="15" defaultRowHeight="20"/>
<sheetData><row r="1"><c r="A1"><v>3</v></c>
<c r="B1" t="inlineStr"><is><t>← 表示件数（1～4）</t></is></c>
<c r="G1" s="1" t="inlineStr"><is><t>拠点</t></is></c>
<c r="H1" s="1" t="inlineStr"><is><t>売上</t></is></c></row>
<row r="2"><c r="A2" s="1" t="inlineStr"><is><t>拠点</t></is></c>
<c r="B2" s="1" t="inlineStr"><is><t>売上</t></is></c>
<c r="G2"><f>_xlfn.TAKE(_xlfn._xlws.SORT(A3:B6,2,-1),A1)</f></c></row>
{"".join(rows)}</sheetData>
<pageSetup orientation="landscape" paperSize="9" fitToWidth="1" fitToHeight="1"/>
<drawing r:id="wxeleDrawing"/></worksheet>"""
            elif part == "xl/charts/wxele-chart0-0.xml":
                data = data.decode().replace("商品別売上", "拠点別売上")
                data = data.replace("<c:cat>", "<c:tx><c:v>売上</c:v></c:tx><c:cat>")
                for col, ref in enumerate(("$A$2:$A$4", "$D$2:$D$4"), 1):
                    data = data.replace("!" + ref, f"!_wxele_chart_0_{col}")
            elif part == "xl/drawings/wxele-drawing0.xml":
                data = data.replace(b"<xdr:col>5</xdr:col>", b"<xdr:col>8</xdr:col>")
            out.writestr(part, data)


def check_chart(z, rows, ranked):
    chart = ET.fromstring(z.read("xl/charts/wxele-chart0-0.xml"))
    for i, kind in enumerate(("str", "num")):
        ref = chart.find(f".//{{*}}ser//{{*}}{kind}Ref")
        assert ref.findtext("{*}f").endswith(f"!_wxele_chart_0_{i+1}")
        cache = ref.find(f"{{*}}{kind}Cache")
        values = [pt.findtext("{*}v") for pt in cache.findall("{*}pt")]
        assert values == [str(row[i]) for row in ranked[:rows]], values
        assert int(cache.find("{*}ptCount").get("val")) == rows


def create(book, kind):
    if kind == "chart":
        return create_chart(book)
    source = Path(__file__).resolve().parents[1] / "examples/売上集計.xlsx"
    with zipfile.ZipFile(source) as src, zipfile.ZipFile(book, "x") as out:
        for part in src.namelist():
            data = src.read(part)
            if part == "xl/workbook.xml":
                names = f'<definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">{area}</definedName></definedNames>'
                data = data.replace(b"</sheets>", b"</sheets>" + names.encode())
            elif part == "xl/worksheets/wxele-sheet1.xml":
                formula = "_xlfn.SEQUENCE(A1,2,101)"
                rows = []
                if kind == "sales":
                    formula = "_xlfn.TAKE(_xlfn._xlws.SORT(_xlfn.VSTACK(A2:B3,D2:E3),2,-1),A1)"
                # The first table is in ascending order. The highest two amounts are
                # deliberately split between the two input ranges.
                for r, left, right in [(2, 2, 0), (3, 1, 3)]:
                    cells = []
                    if kind == "sales":
                        for col, price, i in (("A", "B", left), ("D", "E", right)):
                            name, amount = sales[i]
                            cells.append(f'<c r="{col}{r}" t="inlineStr"><is><t>{name}</t></is></c>'
                                         f'<c r="{price}{r}"><v>{amount}</v></c>')
                    if r == 2:
                        cells.append(f'<c r="G2"><f>{formula}</f></c>')
                    rows.append(f'<row r="{r}">{"".join(cells)}</row>')
                data = f"""<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetFormatPr defaultColWidth="15" defaultRowHeight="20"/>
<sheetData><row r="1"><c r="A1"><v>3</v></c></row>{"".join(rows)}
<row r="9"><c r="I9" t="inlineStr"><is><t>非公開</t></is></c></row></sheetData></worksheet>"""
            out.writestr(part, data)


def check(book, pdf, stage, kind):
    edited = stage == "edited"
    rows = 2 if edited else int(stage)
    ranked = [("Việt", 600), *sales[:3]] if edited else sales
    with zipfile.ZipFile(book) as z:
        workbook = ET.fromstring(z.read("xl/workbook.xml"))
        if kind == "chart":
            check_chart(z, rows, ranked)
        expected_area = chart_area if kind == "chart" else area
        assert workbook.findtext(".//{*}definedName[@name='_xlnm.Print_Area']") == expected_area
        sheet = ET.fromstring(z.read("xl/worksheets/wxele-sheet1.xml"))
    cells = {c.get("r"): c for c in sheet.findall(".//{*}c")}
    assert cells["A1"].findtext("{*}v") == str(rows)
    if edited:
        assert cells["B5"].findtext("{*}v") == "600"
    assert cells["G2"].get("cm")
    formula = cells["G2"].find("{*}f")
    assert formula.get("ref") == f"G2:H{rows + 1}"
    assert formula.get("t") == "array"
    assert "A1" in formula.text
    if kind == "sales":
        for function in ("TAKE", "SORT", "VSTACK"):
            assert function + "(" in formula.text, formula.text
    expected = []
    for r in range(2, 6):
        for j, col in enumerate("GH"):
            cell = cells.get(f"{col}{r}")
            if r > rows + 1:
                assert cell is None or not cell.findtext("{*}v"), (r, col)
                continue
            value = str(ranked[r-2][j] if kind != "sequence" else 101 + (r-2)*2 + j)
            assert cell.findtext("{*}v") == value, (r, col, ET.tostring(cell))
            expected.append(value)
    page, = pages(pdf)
    text = "".join(op for op in page if isinstance(op, str))
    if kind == "chart":
        assert "拠点別売上" in text and "表示件数" not in text, text
        assert "".join(expected) in text, text
        assert all(stale not in text for stale in ("日本語", "한국어", "Tiếng", "系列1")), text
        # Isolate the filled bars from the wide chart background, legend
        # swatches, cell headings and clipping rectangles in this fixture.
        bars = []
        for op, next_op in zip(page, page[1:]):
            if isinstance(op, bytes) and op.endswith(b" re") and next_op == b"f":
                x, y, w, h = map(float, op.split()[:4])
                if 20 < w < 100 and h > 20:
                    bars.append((x, y, h))
        bars.sort()
        assert len(bars) == rows, bars
        for (_, y, height), (_, amount) in zip(bars, ranked):
            assert abs(y - bars[0][1]) < .01, bars
            assert abs(height - bars[0][2] * amount / ranked[0][1]) < .01, bars
        for i, (label, _) in enumerate(ranked):
            assert text.count(label) == (2 if i < rows else 0), text
    else:
        assert text == "".join(expected), (text, expected)
    print(book, rows, text)
    return page


def windows(folder, bundle, driver, kind):
    source = folder / "source.xlsx"
    stages = [("4", "--spill-four"), ("2", "--spill-two")]
    if kind == "chart":
        stages.append(("edited", "--spill-price"))
    for stage, mode in stages:
        out = folder / f"windows-{stage}"
        book, pdf, png = out / "sales.xlsx", out / "sales.pdf", out / "sales.png"
        exe = [bundle / "wxele.exe", "--portable-fonts"]
        for cmd in ([driver, bundle, source, out, mode], [*exe, "--export-print", book, pdf],
                    [*exe, "--render", book, png, "--print-layout", "--page", "1"]):
            subprocess.run(cmd, stdin=subprocess.DEVNULL, check=True, timeout=75)
        linux = folder / stage
        assert check(book, pdf, stage, kind) == check(linux.with_suffix(".xlsx"), linux.with_suffix(".pdf"), stage, kind)
        assert png.read_bytes() == linux.with_suffix(".png").read_bytes()
        source = book


if __name__ == "__main__":
    action, kind, *args = sys.argv[1:]
    if kind not in ("sales", "sequence", "chart"):
        raise SystemExit("Expected sales, sequence or chart")
    if action == "create":
        create(Path(args[0]), kind)
    elif action == "check":
        check(Path(args[0]), Path(args[1]), args[2], kind)
    elif action == "windows":
        windows(*map(Path, args), kind)
    else:
        raise SystemExit("Expected create, check or windows")
