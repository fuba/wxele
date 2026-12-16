"""Check the pinned Apache POI SimpleWithImages.xls without a runtime Office dependency."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

# https://github.com/apache/poi/blob/f66927954a29cf1f5b86614fdf1816e6321c8aea/test-data/spreadsheet/SimpleWithImages.xls
binary, source = map(Path, sys.argv[1:])
raw = source.read_bytes()
assert hashlib.sha256(raw).hexdigest() == "dd35970bf68df7bb609b681634602ead30001816009c791012d00b5563ab9314"
doc = json.loads(subprocess.check_output([binary, "--inspect", source], stdin=subprocess.DEVNULL, timeout=45))
sheet = doc["content"]["Sheets"][0]
pictures = sheet["pictures"]
# The original JPEG crosses a BIFF CONTINUE header at file offset 10148.
expected = [("clock", raw[2041:10148] + raw[10152:14033]), ("painting", raw[14102:14853])]
assert len(pictures) == len(expected), [p["name"] for p in pictures]
for picture, (name, data) in zip(pictures, expected):
    assert picture["name"] == name, picture["name"]
    assert bytes(picture["data"]) == data, name
    assert "OneCell" in picture["anchor"] and not picture["skip_print"], name
# There are two further vector objects (WMF/EMF) which cannot be regenerated.
assert sheet["unsupported_xls_pictures"]
assert any("画像" in warning for warning in doc["warnings"])
print("Verified both original image streams, anchoring and warning for vector objects")
