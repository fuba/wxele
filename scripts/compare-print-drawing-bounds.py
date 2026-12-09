import json
import subprocess
import sys
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter


def drawing_masks(renderer, pdf, page):
    pixels = subprocess.check_output(
        [renderer, "-f", str(page), "-l", str(page), "-singlefile",
         "-r", "96", "-gray", pdf],
    )
    with Image.open(BytesIO(pixels)) as image:
        # The printer can tint the entire paper slightly. Measure the marks
        # relative to the lightest pixel to keep a pale chart fill visible.
        background = image.getextrema()[1]
        mask = image.point(lambda value: 255 if value <= background - 3 else 0)
        content = image.point(lambda value: 255 if value <= background - 12 else 0)
        details = {"size_px": image.size, "background": background, "bounds_px": mask.getbbox()}
        return details, content


def unmatched_ink(source, target, tolerance):
    nearby = target.filter(ImageFilter.MaxFilter(2 * tolerance + 1)) if tolerance else target
    unmatched = ImageChops.subtract(source, nearby).histogram()[255]
    return unmatched / max(1, source.histogram()[255])


def main(renderer, verification, output, tolerance):
    tolerance = int(tolerance)
    results = json.loads(Path(verification).read_text(encoding="utf-8-sig"))
    comparisons = []
    ink_tolerance = 0.01
    for result in results:
        for page in range(1, result["pages"] + 1):
            direct, direct_ink = drawing_masks(renderer, result["export"], page)
            printer, printer_ink = drawing_masks(renderer, result["printer_pdf"], page)
            first, second = direct["bounds_px"], printer["bounds_px"]
            delta = (
                max(abs(a - b) for a, b in zip(first, second))
                if first is not None and second is not None else None
            )
            same_size = direct["size_px"] == printer["size_px"]
            bounds_match = same_size and (
                (first is None and second is None)
                or (delta is not None and delta <= tolerance)
            )
            missing = unmatched_ink(direct_ink, printer_ink, tolerance) if same_size else None
            extra = unmatched_ink(printer_ink, direct_ink, tolerance) if same_size else None
            ink_matches = same_size and max(missing, extra) <= ink_tolerance
            comparisons.append({
                "format": result["format"],
                "page": page,
                "direct": direct,
                "printer": printer,
                "max_delta_px": delta,
                "missing_ink_fraction": missing,
                "extra_ink_fraction": extra,
                "matches": bounds_match and ink_matches,
            })
    report = {"dpi": 96, "tolerance_px": tolerance, "ink_tolerance": ink_tolerance, "pages": comparisons}
    Path(output).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for page in comparisons:
        if not page["matches"]:
            print(f'{page["format"]} page {page["page"]}: drawing bounds or ink differ', file=sys.stderr)
    return 0 if all(page["matches"] for page in comparisons) else 1


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
