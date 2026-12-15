"""Compare independent wildcard edits in two packages from the WSL checkout.

Set WXELE_SEARCH_OUTPUT to an unused directory and run
scripts/test-linux-search-options.sh <linux-binary> cross first.
Pass that directory, Linux binary, Windows bundle and compiled isolated-windows
driver in order. Use relative paths on the shared filesystem for Windows.
"""
import argparse
import json
from pathlib import Path
import runpy
import subprocess
import tempfile


def inspect(binary, path):
    raw = subprocess.check_output([binary, "--portable-fonts", "--inspect", path],
                                  stdin=subprocess.DEVNULL, timeout=60)
    sheets = json.loads(raw)["content"]["Sheets"]
    return [{key: (cell["input"], cell["value_type"], cell["value"])
             for key, cell in sheet["cells"].items()} for sheet in sheets]


def compare(folder, linux, bundle, driver):
    pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
    source = folder / "source.xlsx"
    original = inspect(linux, source)
    if len(original) != 2 or [len(sheet) for sheet in original] != [4, 8]:
        raise ValueError("Expected the two-sheet cross fixture")
    for sheet, keys in enumerate([["A1"], ["A1", "A2", "A5", "A6"]]):
        for key in keys:
            if not original[sheet][key][0].startswith("1"):
                raise ValueError(f"Unexpected source in sheet {sheet + 1}, {key}")
            original[sheet][key] = ("7", 1, "7")
    # Keep the Windows output separate and retain failed workbooks for diagnosis.
    if folder.is_absolute():
        raise ValueError("Use a relative directory under the WSL checkout")
    out = Path(tempfile.mkdtemp(prefix="windows-", dir=folder)).resolve().relative_to(Path.cwd())
    target = out / "edited"
    subprocess.run([driver, bundle, source, target, "--sheet-wildcard"],
                   check=True, stdin=subprocess.DEVNULL, timeout=65)
    reference = None
    for name, binary, book in [
        ("linux", linux, folder / "linux.xlsx"),
        ("windows", bundle / "wxele.exe", target / "sales.xlsx"),
    ]:
        data = inspect(binary, book)
        if data != original:
            raise ValueError(f"{book}: unexpected inputs, types or results: {data}")
        pdf = out / f"{name}.pdf"
        subprocess.run([binary, "--portable-fonts", "--export-print", book, pdf,
                        "--locale", "ja-JP"], check=True, stdin=subprocess.DEVNULL, timeout=60)
        commands = pages(pdf)
        text = ["".join(s for s in page if isinstance(s, str)) for page in commands]
        if text != ["71👩‍💻321👩‍💻31👩‍💻32", "771東京31東京3377"]:
            raise ValueError(f"{pdf}: unexpected printable cells: {text}")
        if reference is not None and commands != reference:
            raise ValueError(f"{pdf}: different print commands")
        reference = commands
    print("Wildcard replacement: matching inputs, types, results and print commands on two pages")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("folder", "linux", "bundle", "driver"):
        parser.add_argument(arg, type=Path)
    compare(**vars(parser.parse_args()))
