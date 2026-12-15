"""Render the 16 saved test-linux-print-criteria.sh files with two builds.

Run from the checkout in WSL with a relative fixtures directory so the Windows
executable receives paths it can open. No graphical sessions are needed.
"""
from pathlib import Path
import argparse
import runpy
import subprocess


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
            reference = None
            for index, binary in enumerate(binaries):
                pdf = output / f"{name}-{index}.pdf"
                subprocess.run([binary, "--portable-fonts", "--export-print", source, pdf,
                                "--locale", "ja-JP"], check=True, stdin=subprocess.DEVNULL,
                               stdout=subprocess.DEVNULL, timeout=60)
                result = pages(pdf)
                if len(result) != 1:
                    raise ValueError(f"{pdf}: expected one page, got {len(result)}")
                text = "".join(op for op in result[0] if isinstance(op, str))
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
