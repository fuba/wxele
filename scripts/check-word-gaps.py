"""Make a Japanese delivery list and compare printed DOCX/DOC pages across packages."""
import argparse
from pathlib import Path
import runpy
import subprocess
import zipfile

here = Path(__file__).resolve().parent
print_pages = runpy.run_path(str(here / "compare-business-prints.py"))["print_pages"]


def fixture(folder, default_margins):
    def cell(value):
        return f'<w:tc><w:p><w:r><w:t>{value}</w:t></w:r></w:p></w:tc>'

    borders = "".join(f'<w:{side} w:val="single" w:sz="4" w:color="808080"/>'
                      for side in ("top", "left", "bottom", "right", "insideH", "insideV"))
    grid = '<w:gridCol w:w="2600"/>' * 3
    header = "".join(map(cell, ["分類", "品名・数量", "備考"]))
    rows = "".join(
        '<w:tr><w:trPr><w:gridBefore w:val="1"/><w:gridAfter w:val="1"/>'
        '<w:wBefore w:type="dxa" w:w="1800"/><w:wAfter w:type="pct" w:w="1000"/>'
        '<w:trHeight w:val="600" w:hRule="atLeast"/></w:trPr>'
        + cell(f"明細{i:03}　鉛筆 {i}本") + '</w:tr>' for i in range(1, 41))
    margins = "" if default_margins else (
        '<w:pgMar w:gutter="0" w:top="720" w:left="720" w:right="720" '
        'w:bottom="720" w:header="288" w:footer="288"/>')
    xml = ('<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
           'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
           '<w:body><w:p><w:r><w:t>納品一覧</w:t></w:r></w:p>'
           f'<w:tbl><w:tblPr><w:tblBorders>{borders}</w:tblBorders>'
           '<w:tblLayout w:type="autofit"/></w:tblPr>'
           f'<w:tblGrid>{grid}</w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr>{header}</w:tr>'
           f'{rows}</w:tbl><w:p><w:r><w:t>以上</w:t></w:r></w:p>'
           f'<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>{margins}</w:sectPr></w:body></w:document>')
    folder.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(here.parent / "examples/はじめに.docx") as source, \
            zipfile.ZipFile(folder / "delivery.docx", "x", zipfile.ZIP_DEFLATED) as out:
        for name in source.namelist():
            out.writestr(name, xml.encode() if name == "word/document.xml" else source.read(name))


def check(binary, folder, destination, reference):
    def run(*args):
        subprocess.run([binary, "--portable-fonts", *args, "--locale", "ja-JP"],
                       check=True, timeout=60, stdin=subprocess.DEVNULL)

    destination.mkdir(parents=True, exist_ok=True)
    previous = None
    for suffix in ("docx", "doc"):
        source = folder / ("delivery." + suffix)
        pdf = destination / (source.name + ".pdf")
        run("--export-print", source, pdf)
        pages = print_pages(pdf)
        assert len(pages) == 2, len(pages)
        if reference:
            assert pages == print_pages(reference / pdf.name), f"PDF differs across OS: {suffix}"
        if previous:
            assert pages == previous, "DOC and DOCX drawing commands differ"
        previous = pages
        texts = []
        for number, page in enumerate(pages, 1):
            text = "".join(item for item in page if isinstance(item, str))
            texts.append(text)
            for label in ("分類", "品名・数量", "備考"):
                assert text.count(label) == 1, text
            # A4, 36 pt margins. Verify the geometry independently so that
            # identical regressions in both formats cannot pass comparison.
            clips = [item.split() for item in page
                     if isinstance(item, bytes) and item.endswith(b" re")]
            assert abs(float(clips[0][2]) - 90) < .01, clips[:3]
            assert abs(float(clips[2][2]) - (595.3 - 72) * .2) < .01, clips[:3]
            starts = [float(page[i-1].split()[4]) for i, item in enumerate(page) if item == "明"]
            assert len(starts) == (24 if number == 1 else 16), starts
            assert all(abs(x - (36 + 90 + 5.4)) < .01 for x in starts), starts
            png = destination / f"{source.name}.{number}.png"
            run("--render", source, png, "--print-layout", "--page", str(number))
            if reference:
                assert png.read_bytes() == (reference / png.name).read_bytes(), png
            if suffix == "doc":
                assert png.read_bytes() == (destination / f"delivery.docx.{number}.png").read_bytes(), png
        combined = "".join(texts)
        assert combined.count("明細") == 40 and combined.count("納品一覧") == 1
        offsets = [combined.index(f"明細{i:03}") for i in range(1, 41)]
        assert offsets == sorted(offsets), texts
        print(f"{suffix}: verified {len(pages)} pages and 40 lines")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--default-margins", action="store_true")
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--reference", type=Path)
    args = parser.parse_args()
    if args.binary:
        check(args.binary, args.folder, args.output or args.folder, args.reference)
    else:
        fixture(args.folder, args.default_margins)
