"""Compare test-linux-word-paste-table.sh outputs with both packaged readers.

Run from WSL with a relative input directory shared by both readers.
"""
import argparse
import json
from pathlib import Path
import runpy
import subprocess

print_pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]
cases = {
    "pasted-paragraphs-table": ["東京支店", "芝公園\n本館", "3", "015", "大阪支店", "4", "024"],
    "edited-parts-table": ["追加明細103", "2", "206", "追加明細104\n港区芝", "3\t箱", "0312"],
    "grown-table": ["追加明細103", "2", "206", "追加明細104", "3", "0312"],
}


def compare(directory, binaries):
    output = directory / "rendered"
    output.mkdir()
    for stem, expected in cases.items():
        baseline = None
        for extension in ("docx", "doc"):
            source = directory / f"{stem}.{extension}"
            for platform, binary in zip(("linux", "windows"), binaries):
                pdf = output / f"{platform}-{source.name}.pdf"
                command = [binary, "--portable-fonts"]
                data = subprocess.check_output(command + ["--inspect", source],
                                               stdin=subprocess.DEVNULL, timeout=60)
                rows = [p["text"] for p in json.loads(data)["content"]["Text"]]
                start = rows.index(expected[0])
                if rows[start:start + len(expected)] != expected:
                    raise ValueError(f"{platform} {source}: edited cells differ")
                subprocess.run(command + ["--export-print", source, pdf, "--locale", "ja-JP"],
                               stdin=subprocess.DEVNULL, check=True, timeout=60)
                pages = print_pages(pdf)
                text = "".join(op for page in pages for op in page if isinstance(op, str))
                labels = ["東京支店", "大阪支店", "最終明細102"]
                if stem == "pasted-paragraphs-table":
                    labels.extend(["芝公園", "本館"])
                else:
                    labels.extend(["追加明細103", "追加明細104", "0312"])
                if stem == "edited-parts-table":
                    labels.extend(["港区芝", "箱"])
                if len(pages) != 4 or any(label not in text for label in labels):
                    raise ValueError(f"{pdf}: missing pages or edited text")
                if baseline is None:
                    baseline = rows, pages
                elif baseline != (rows, pages):
                    raise ValueError(f"{pdf}: paragraphs or print commands differ from Linux DOCX")
            print(f"{source.name}: matching paragraphs and print commands (4 pages)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("linux")
    parser.add_argument("windows")
    args = parser.parse_args()
    compare(args.directory, (args.linux, args.windows))
