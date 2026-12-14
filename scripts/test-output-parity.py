"""Compare odd/even PDF selections with the same pages in the full print job."""
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile

commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]


def pages(path):
    result = []
    for op in commands(path):
        if isinstance(op, tuple) and op[0] == "page":
            result.append([])
        else:
            result[-1].append(op)
    return result


with tempfile.TemporaryDirectory() as temp:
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
                 ("偶数", list(range(1, count, 2)))]
        if count > 1:
            cases.extend([("even ２：", [1]), ("odd 2", [])])
        for i, (spec, expected) in enumerate(cases):
            dest = Path(temp) / f"{sample}-{i}.pdf"
            args = [sys.argv[1], "--export-print", source, dest]
            if spec:
                args.extend(["--pages", spec])
            run = subprocess.run(args, capture_output=True, timeout=45)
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
            if actual != [full[n] for n in expected]:
                raise ValueError(f"{sample}: page content changed for {spec}")
        print(f"{sample}: odd/even print commands and empty selection verified")
