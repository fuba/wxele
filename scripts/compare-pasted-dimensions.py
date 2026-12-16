"""Compare PDF layout before and after pasting dimensions in the Linux GUI.

Run test-linux-range-drag.sh <linux-binary> <mode> <root>/<mode> for widths,
widths-heading, heights and heights-heading first. Use checkout-relative WSL
paths for the Windows executable and root. The Windows side only reads files.
"""
import argparse
from pathlib import Path
import runpy
import subprocess


def marker(page):
    text = "".join(op for op in page if isinstance(op, str))
    if not text.endswith("END") or text.count("E") != 1:
        raise ValueError(f"Expected one E5 marker, got {text!r}")
    matrix = page[page.index("E") - 1].split()
    if matrix[:4] != [b"1", b"0", b"0", b"1"] or matrix[-1] != b"Tm":
        raise ValueError(f"Unexpected text transform {matrix}")
    return float(matrix[4]), float(matrix[5])


pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]


def check_displacement(folder, mode):
    before, = pages(folder / "source.pdf")
    after, = pages(folder / "linux.pdf")
    x, y = marker(before)
    moved_x, moved_y = marker(after)
    dx, dy = moved_x - x, y - moved_y
    # A first save must not shift the baseline when materializing default styles.
    expected = (61.5, 0) if mode.startswith("widths") else (0, 21)
    if abs(dx - expected[0]) > .01 or abs(dy - expected[1]) > .01:
        raise ValueError(f"{mode}: unexpected E5 displacement {dx}, {dy}")
    return dx, dy, after


def compare(root, windows):
    for axis in ("widths", "heights"):
        cell_output = None
        for mode in (axis, axis + "-heading"):
            folder = root / mode
            dx, dy, after = check_displacement(folder, mode)
            if cell_output is not None and after != cell_output:
                raise ValueError(f"{mode}: cell and heading menus printed differently")
            cell_output = after
            for stage, name in (("source", "windows-source.pdf"), ("linux", "windows.pdf")):
                output = folder / name
                if output.exists():
                    raise FileExistsError(output)
                subprocess.run([windows, "--portable-fonts", "--export-print",
                                folder / f"{stage}.xlsx", output], check=True,
                               stdin=subprocess.DEVNULL, timeout=60)
                if pages(output) != pages(folder / f"{stage}.pdf"):
                    raise ValueError(f"{mode} {stage}: Windows and Linux print commands differ")
            print(f"{mode}: E5 moved right {dx:.2f} pt, down {dy:.2f} pt, matching print commands")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("windows", type=Path)
    args = parser.parse_args()
    compare(args.root, args.windows)
