"""Compare the reopened document to its input and inspect the printed text."""
import json
import runpy
import sys
from pathlib import Path

root = Path(sys.argv[1])
ext = sys.argv[2]
before, after = [
    json.loads((root / name).read_text(encoding="utf-8"))["content"]
    for name in ("before.json", "after.json")
]
if ext.startswith("xls"):
    def values(content):
        return {key: cell["display"] for key, cell in content["Sheets"][0]["cells"].items()
                if cell["display"]}

    expected = values(before)
    expected["A3"] = "東京"
    actual = values(after)
elif ext.startswith("doc"):
    expected = [p["text"] for p in before["Text"]]
    expected[1] = "東京"
    actual = [p["text"] for p in after["Text"]]
else:
    expected = [(s["title"], s["body"]) for s in before["Slides"]]
    expected[0] = ("東京", expected[0][1])
    actual = [(s["title"], s["body"]) for s in after["Slides"]]
assert actual == expected, (ext, actual, expected)
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
text = "".join(c for c in commands(root / "result.pdf") if isinstance(c, str))
assert "東京" in text, (ext, text[:300])
print(f"{ext}: Japanese IME replacement, same-format reopen and printed text verified")
