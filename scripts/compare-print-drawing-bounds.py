import json
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from PIL import Image


def drawing_bounds(renderer, pdf, page, temporary_path):
    prefix = temporary_path / "page"
    subprocess.run(
        [renderer, "-f", str(page), "-l", str(page), "-singlefile",
         "-r", "96", "-gray", pdf, str(prefix)],
        check=True,
    )
    with Image.open(prefix.with_suffix(".pgm")) as image:
        # The printer can tint the entire paper slightly. Measure the marks
        # relative to the lightest pixel to keep a pale chart fill visible.
        background = image.getextrema()[1]
        mask = image.point(lambda value: 255 if value <= background - 3 else 0)
        return {"size_px": image.size, "background": background, "bounds_px": mask.getbbox()}


def main(renderer, verification, output, tolerance):
    tolerance = int(tolerance)
    results = json.loads(Path(verification).read_text(encoding="utf-8-sig"))
    comparisons = []
    with TemporaryDirectory(prefix="wxele-print-bounds-") as temporary:
        for result in results:
            for page in range(1, result["pages"] + 1):
                direct = drawing_bounds(renderer, result["export"], page, Path(temporary))
                printer = drawing_bounds(renderer, result["printer_pdf"], page, Path(temporary))
                first, second = direct["bounds_px"], printer["bounds_px"]
                delta = (
                    max(abs(a - b) for a, b in zip(first, second))
                    if first is not None and second is not None else None
                )
                matches = direct["size_px"] == printer["size_px"] and (
                    (first is None and second is None)
                    or (delta is not None and delta <= tolerance)
                )
                comparisons.append({
                    "format": result["format"],
                    "page": page,
                    "direct": direct,
                    "printer": printer,
                    "max_delta_px": delta,
                    "matches": matches,
                })
    report = {"dpi": 96, "tolerance_px": tolerance, "pages": comparisons}
    Path(output).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for page in comparisons:
        if not page["matches"]:
            print(f'{page["format"]} page {page["page"]}: drawing bounds differ', file=sys.stderr)
    return 0 if all(page["matches"] for page in comparisons) else 1


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
