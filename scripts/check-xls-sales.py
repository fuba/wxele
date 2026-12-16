"""Verify a packaged Wxele against the edited XLS from test-linux-xls-sales.sh."""
from pathlib import Path
import argparse
import json
import runpy
import subprocess

commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]


def verify(binary, book, output, reference=None):
    output.mkdir()
    def run(*args):
        return subprocess.check_output([binary, "--portable-fonts", *args],
                                       stdin=subprocess.DEVNULL, timeout=60)

    cells = json.loads(run("--inspect", book))["content"]["Sheets"][0]["cells"]
    rows = [(cells[f"A{i}"]["input"], cells[f"A{i}"]["display"]) for i in range(9, 15)]
    if not all(formula.startswith("=") for formula, _ in rows) or [
        value for _, value in rows
    ] != ["13600", "3", "4500", "2", "3", "9"]:
        raise ValueError(f"Unexpected edited sales results: {rows}")
    (output / "sales.json").write_text(json.dumps(rows), encoding="utf-8")
    pdf = output / "sales.pdf"
    run("--export-print", book, pdf, "--locale", "ja-JP")
    drawing = list(commands(pdf))
    pages = []
    for item in drawing:
        if isinstance(item, tuple) and item[0] == "page":
            pages.append("")
        elif isinstance(item, str):
            pages[-1] += item
    if len(pages) != 2 or not pages[0].endswith("1360034500239") or "合計1217600" not in pages[0]:
        raise ValueError(f"Printed totals or pagination changed: {pages}")
    if reference:
        if drawing != list(commands(reference / pdf.name)):
            raise ValueError("Different PDF drawing commands")
        if (output / "sales.json").read_bytes() != (reference / "sales.json").read_bytes():
            raise ValueError("Different formulas or values")
    for page in range(1, len(pages) + 1):
        image = output / f"sales-{page}.png"
        run("--render", book, image, "--print-layout", "--page", str(page), "--locale", "ja-JP")
        data = image.read_bytes()
        if not data.startswith(b"\x89PNG\r\n\x1a\n") or (reference and data != (reference / image.name).read_bytes()):
            raise ValueError(f"Invalid or different preview page {page}")
    print("Verified six live formulas, printed sales totals and two previews")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "book", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--reference", type=Path)
    verify(**vars(parser.parse_args()))
