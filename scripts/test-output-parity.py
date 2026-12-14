"""Compare reverse and odd/even PDF selections with the same pages in the full print job."""
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile

pages = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["print_pages"]


# Keep output paths relative so a Windows build can also be exercised from WSL.
with tempfile.TemporaryDirectory(dir=Path.cwd()) as output:
    temp = Path(output).relative_to(Path.cwd())
    for source, count in [
        (Path("examples/売上月報.xlsx"), 3),
        (Path("examples/月次報告書.docx"), 2),
        (Path("examples/紹介.pptx"), 2),
        (Path("examples/見積書.xls"), 1),
        (Path("examples/案内状.doc"), 1),
        (Path("research/compatibility-fixtures/apache-poi/basic_test_ppt_file.ppt"), 2),
    ]:
        sample = source.name
        cases = [("", list(range(count))), ("奇数", list(range(0, count, 2))),
                 ("偶数", list(range(1, count, 2))),
                 ("逆順", list(reversed(range(count)))),
                 ("reverse odd", list(reversed(range(0, count, 2)))),
                 ("逆順　偶数", list(reversed(range(1, count, 2))))]
        if count > 1:
            cases.extend([("even ２：", [1]), ("odd 2", [])])
        if count >= 2:
            cases.extend([("2:", list(range(1, count))), (":1", [0])])
        if count >= 3:
            cases.extend([("1、3", [0, 2]), ("逆順 １、３", [2, 0]), ("reverse odd 1:2,2:", [2, 0]),
                          ("2:3", [1, 2]), ("奇数 １〜２、２：", [0, 2]),
                          ("逆順 偶数 １〜２、２：", [1])])
        for i, (spec, expected) in enumerate(cases):
            dest = temp / f"{sample}-{i}.pdf"
            args = [sys.argv[1], "--export-print", source, dest]
            if spec:
                args.extend(["--pages", spec])
            run = subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True, timeout=45)
            if not expected:
                if run.returncode == 0 or dest.exists():
                    raise ValueError(f"{sample}: empty selection produced output")
                continue
            run.check_returncode()
            actual = pages(dest)
            if not spec:
                full = actual
                if len(full) != count or not all(full) or (count > 1 and full[0] == full[1]):
                    raise ValueError(f"{sample}: unexpected reference pages")
            if expected != list(range(len(expected))):
                labels = [int(n) for n in re.findall(rb"/St (\d+)\b", dest.read_bytes())]
                starts = [n + 1 for j, n in enumerate(expected)
                          if j == 0 or n != expected[j - 1] + 1]
                if labels != starts:
                    raise ValueError(f"{sample}: unexpected original page labels {labels}")
            if actual != [full[n] for n in expected]:
                raise ValueError(f"{sample}: page content changed for {spec}")
        print(f"{sample}: reverse and odd/even print commands and empty selection verified")
