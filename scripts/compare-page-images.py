import json
import sys
from pathlib import Path

from PIL import Image, ImageChops


def compare(reference_path: Path, actual_path: Path, output_path: Path) -> dict:
    with Image.open(reference_path) as reference_file, Image.open(actual_path) as actual_file:
        reference = reference_file.convert("RGB")
        actual = actual_file.convert("RGB")
    width = min(reference.width, actual.width)
    height = min(reference.height, actual.height)
    overlap = (0, 0, width, height)
    common_reference = reference.crop(overlap)
    common_actual = actual.crop(overlap)
    red, green, blue = ImageChops.difference(common_reference, common_actual).split()
    mask = ImageChops.lighter(red, ImageChops.lighter(green, blue)).point([0] + [255] * 255)
    bounds = mask.getbbox()
    same_size = reference.size == actual.size
    if bounds is not None or not same_size:
        canvas_size = (max(reference.width, actual.width), max(reference.height, actual.height))
        canvas = Image.new("RGB", canvas_size, (235, 235, 235))
        canvas.paste((163, 208, 245), (0, 0, reference.width, reference.height))
        canvas.paste((252, 196, 135), (0, 0, actual.width, actual.height))
        background = Image.blend(common_reference.convert("L").convert("RGB"), Image.new("RGB", (width, height), "white"), 0.7)
        background.paste((210, 0, 60), mask=mask)
        canvas.paste(background, (0, 0))
        canvas.save(output_path)
    return {
        "SamePixelSize": same_size,
        "ChangedPixels": mask.histogram()[255],
        "BoundsPx": bounds,
        "ReferenceOnlyPixels": reference.width * reference.height - width * height,
        "WxeleOnlyPixels": actual.width * actual.height - width * height,
        "Image": str(output_path) if bounds or not same_size else None,
    }


if __name__ == "__main__":
    print(json.dumps(compare(*(Path(value) for value in sys.argv[1:]))))
