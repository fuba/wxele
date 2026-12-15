"""Compare 16 saved test-linux-print-criteria.sh files and four paginated forms across two builds.

Run from the checkout in WSL with a relative fixtures directory so the Windows
executable receives paths it can open. No graphical sessions are needed.
"""
from pathlib import Path
import argparse
import runpy
import subprocess
import zipfile
import xml.etree.ElementTree as ET


def page_blocks(template, output):
    """Use a fixed form with a page break every five lines and a repeated heading."""
    ns = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
    with zipfile.ZipFile(template) as src:
        book = ET.fromstring(src.read("xl/workbook.xml"))
        names = book.find(ns + "definedNames")
        names.find(ns + "definedName").text = (
            "OFFSET(帳票!$B$1,0,0,1+_xlfn.CEILING.MATH(COUNTA(帳票!$A$2:$A$50),5),1)"
        )
        ET.SubElement(names, ns + "definedName", name="_xlnm.Print_Titles",
                      localSheetId="0").text = "帳票!$1:$1"
        for count in (5, 6, 10, 11):
            sheet = ET.Element(ns + "worksheet")
            data = ET.SubElement(sheet, ns + "sheetData")
            # B contains preprinted line labels, including a sentinel outside the form.
            for i, label in enumerate(["表題", *"一二三四五六七八九十甲乙丙丁戊外"], 1):
                row = ET.SubElement(data, ns + "row", r=str(i))
                if 1 < i <= count + 1:
                    cell = ET.SubElement(row, ns + "c", r=f"A{i}")
                    ET.SubElement(cell, ns + "v").text = str(i - 1)
                cell = ET.SubElement(row, ns + "c", r=f"B{i}", t="inlineStr")
                ET.SubElement(ET.SubElement(cell, ns + "is"), ns + "t").text = label
            breaks = ET.SubElement(sheet, ns + "rowBreaks", count="2", manualBreakCount="2")
            for index in ("6", "11"):
                ET.SubElement(breaks, ns + "brk", id=index, min="0", max="16383", man="1")
            path = output / f"blocks-{count}.xlsx"
            with zipfile.ZipFile(path, "w") as dest:
                for name in src.namelist():
                    if name == "xl/workbook.xml":
                        payload = ET.tostring(book, encoding="utf-8")
                    elif name == "xl/worksheets/sheet1.xml":
                        payload = ET.tostring(sheet, encoding="utf-8")
                    else:
                        payload = src.read(name)
                    dest.writestr(name, payload)
            yield path, ["表題一二三四五", "表題六七八九十", "表題甲乙丙丁戊"][:(count + 4) // 5]


def compare(folder, binaries):
    pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
    output = folder / "rendered"
    output.mkdir()
    for mode in ("COUNTIFS", "MAXIFS", "MINIFS", "LOOKUP", "XMATCH", "AGGREGATE",
                 "CEILING.MATH", "FLOOR.PRECISE"):
        for stage in ("before", "after"):
            name = f"{mode}-{stage}"
            source = folder / (name + ".xlsx")
            expected = "表題一二" if stage == "after" else (
                "表題" if mode in ("LOOKUP", "XMATCH") else "表題一")
            check(source, [expected], binaries, output, pages)
    for source, expected in page_blocks(folder / "CEILING.MATH-before.xlsx", output):
        check(source, expected, binaries, output, pages)


def check(source, expected, binaries, output, pages):
    name = source.stem
    reference = None
    for index, binary in enumerate(binaries):
        pdf = output / f"{name}-{index}.pdf"
        subprocess.run([binary, "--portable-fonts", "--export-print", source, pdf,
                        "--locale", "ja-JP"], check=True, stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, timeout=60)
        result = pages(pdf)
        text = ["".join(op for op in page if isinstance(op, str)) for page in result]
        if text != expected:
            raise ValueError(f"{pdf}: expected {expected!r}, got {text!r}")
        if reference is not None and result != reference:
            raise ValueError(f"{pdf}: different drawing commands")
        reference = result
    print(name, expected, "matching drawing commands")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("binaries", nargs=2)
    args = parser.parse_args()
    compare(args.folder, args.binaries)
