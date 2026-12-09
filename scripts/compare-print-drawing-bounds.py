import json
import subprocess
import sys
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter


def drawing_masks(renderer, pdf, page, dpi):
    pixels = subprocess.check_output(
        [renderer, "-f", str(page), "-l", str(page), "-singlefile",
         "-r", str(dpi), "-gray", pdf],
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


def pad_mask(mask, size):
    if mask.size == size:
        return mask
    padded = Image.new("L", size)
    padded.paste(mask)
    return padded


def main(renderer, verification, output, tolerance, dpi="96"):
    tolerance = int(tolerance)
    dpi = int(dpi)
    results = json.loads(Path(verification).read_text(encoding="utf-8-sig"))
    comparisons = []
    ink_tolerance = 0.01
    for result in results:
        for page in range(1, result["pages"] + 1):
            direct, direct_ink = drawing_masks(renderer, result["export"], page, dpi)
            printer, printer_ink = drawing_masks(renderer, result["printer_pdf"], page, dpi)
            first, second = direct["bounds_px"], printer["bounds_px"]
            delta = (
                max(abs(a - b) for a, b in zip(first, second))
                if first is not None and second is not None else None
            )
            sizes = list(zip(direct["size_px"], printer["size_px"]))
            # Fractional paper dimensions can round to one extra raster pixel.
            # Keep the origin and count any ink in the extra row or column.
            raster_sizes_match = all(abs(a - b) <= 1 for a, b in sizes)
            bounds_match = raster_sizes_match and (
                (first is None and second is None)
                or (delta is not None and delta <= tolerance)
            )
            missing = extra = None
            if raster_sizes_match:
                size = tuple(max(pair) for pair in sizes)
                direct_ink = pad_mask(direct_ink, size)
                printer_ink = pad_mask(printer_ink, size)
                missing = unmatched_ink(direct_ink, printer_ink, tolerance)
                extra = unmatched_ink(printer_ink, direct_ink, tolerance)
            ink_matches = raster_sizes_match and max(missing, extra) <= ink_tolerance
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
    report = {"dpi": dpi, "tolerance_px": tolerance, "ink_tolerance": ink_tolerance, "pages": comparisons}
    Path(output).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    for page in comparisons:
        if not page["matches"]:
            print(f'{page["format"]} page {page["page"]}: drawing bounds or ink differ', file=sys.stderr)
    return 0 if all(page["matches"] for page in comparisons) else 1


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
