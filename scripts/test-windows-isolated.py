"""Run on Windows or WSL from the project root with a precompiled test driver."""
from pathlib import Path
import argparse
import struct
import subprocess
import sys
from verify_sales_edit import verify
import table_sales_fixture


def main(driver, bundle, fixtures, output, mouse):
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
    table = output / "table-source.xlsx"
    table_sales_fixture.create(table, "append")
    appended = run(table, "table", "--table-append") / "sales.xlsx"
    table_sales_fixture.verify(appended, "append")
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
    print("Six Windows GUI captures and five keyboard edits verified.")
    if mouse:
        filtered = run(Path("examples/売上集計.xlsx"), "filter", "--sales-filter") / "sales.xlsx"
        verify(filtered, False, filtered=True)
        failures = []
        for name in ("mouse", "reverse", "handle"):
            try:
                book = run(Path("examples/売上集計.xlsx"), name, "--sales-" + name) / "sales.xlsx"
                verify(book, False, mouse=True)
            except (ValueError, subprocess.SubprocessError) as error:
                failures.append(f"{name}: {error}")
        if failures:
            sys.exit("\n".join(failures))
        print("Forward and reverse selection, fill handle and column resizing verified.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("driver", "bundle", "fixtures", "output"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--mouse", action="store_true", help="Also test synthetic mouse gestures")
    main(**vars(parser.parse_args()))
