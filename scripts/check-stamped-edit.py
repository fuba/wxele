"""Compare a printed estimate against its stamped original and an optional other OS."""
import argparse
import json
from pathlib import Path
import runpy
import subprocess

commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]


def verify(binary, source, edited, reference=None, driver=None):
    if driver:
        # The isolated Windows driver copies the input into a new private directory.
        destination = edited
        subprocess.run([driver, binary.parent, source, destination, "--stamp"],
                       stdin=subprocess.DEVNULL, timeout=90, check=True)
        edited = destination / ("estimate" + source.suffix)

    def run(*args):
        return subprocess.check_output([binary, "--portable-fonts", *args], stdin=subprocess.DEVNULL, timeout=60)

    def inspect(path):
        return json.loads(run("--inspect", path))["content"]["Sheets"][0]

    def seal(ops):
        assert sum(isinstance(op, tuple) and op[0] == "page" for op in ops) == 1
        assert ops[1] == b"0 0 595.28 841.89"
        i, = [idx for idx, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
        assert ops[i][3] is not None
        return ops[i-1], ops[i]

    before, after = inspect(source), inspect(edited)
    assert before["cells"]["C14"]["value"] in ("6", "7")
    assert len(before["pictures"]) == 1 and "C4:D6" in before["merges"]
    for field in ("pictures", "merges", "widths", "heights", "print"):
        assert before[field] == after[field], field
    assert before["cells"].keys() == after["cells"].keys()
    for key, cell in before["cells"].items():
        saved = after["cells"][key]
        assert cell["style"] == saved["style"], key
        if key != "C14":
            assert cell["input"] == saved["input"], key
    for key, expected in {"C14":"8", "E14":"12000", "F14":"96000", "F23":"166000",
                          "F24":"16600", "F25":"182600", "C9":"182600"}.items():
        assert after["cells"][key]["value"] == expected, (key, after["cells"][key]["value"])
    original = edited.with_suffix(".source.pdf")
    pdf = edited.with_suffix(".pdf")
    preview = edited.with_suffix(".png")
    for book, destination in [(source, original), (edited, pdf)]:
        run("--export-print", book, destination, "--locale", "ja-JP")
    result = list(commands(pdf))
    assert seal(list(commands(original))) == seal(result)
    assert "182,600" in "".join(op for op in result if isinstance(op, str))
    run("--render", edited, preview, "--print-layout", "--page", "1", "--locale", "ja-JP")
    assert preview.read_bytes().startswith(b"\x89PNG\r\n\x1a\n")
    if reference:
        assert list(commands(reference / pdf.name)) == result, "PDF drawing commands differ"
        assert (reference / preview.name).read_bytes() == preview.read_bytes(), "Preview differs"
    print("Verified saved styles, transparent stamp and A4 total 182600", edited.suffix,
          "including cross-platform print comparison" if reference else "")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("binary", "source", "edited"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--reference", type=Path)
    parser.add_argument("--driver", type=Path, help="Windows private station driver; edited must be a new directory")
    verify(**vars(parser.parse_args()))
