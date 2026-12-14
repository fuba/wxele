"""Check numeric chart series against saved table records, including calculated cells."""
from pathlib import Path
import re
import sys
import runpy
import xml.etree.ElementTree as ET
import zipfile

action, filename, kind, mode = sys.argv[1:5]
book = Path(filename)
part = "xl/charts/wxele-chart0-0.xml"
fields = {"xVal": "B", "yVal": "D"}
if kind == "bubble":
    fields["bubbleSize"] = "C"
elif kind != "scatter":
    raise ValueError(kind)

if action == "create":
    with zipfile.ZipFile(book) as src, zipfile.ZipFile(book.with_suffix(".tmp"), "x") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == part:
                style = '<c:scatterStyle val="marker"/>' if kind == "scatter" else ""
                refs = "".join(
                    f"<c:{key}><c:numRef><c:f>'売上集計'!${col}$2:${col}$4</c:f></c:numRef></c:{key}>"
                    for key, col in fields.items()
                )
                plot = f"""<c:plotArea><c:{kind}Chart>{style}
                  <c:ser><c:idx val="0"/><c:order val="0"/>{refs}</c:ser>
                  <c:axId val="10"/><c:axId val="20"/></c:{kind}Chart>
                  <c:valAx><c:axId val="10"/><c:scaling/><c:axPos val="b"/><c:crossAx val="20"/></c:valAx>
                  <c:valAx><c:axId val="20"/><c:scaling/><c:axPos val="l"/><c:crossAx val="10"/></c:valAx>
                </c:plotArea>"""
                data = re.sub("<c:plotArea>.*?</c:plotArea>", plot, data.decode(), flags=re.S).encode()
                data = re.sub(rb"<c:legend>.*?</c:legend>", b"", data, flags=re.S)
            dst.writestr(name, data)
    book.with_suffix(".tmp").replace(book)
elif action == "verify":
    with zipfile.ZipFile(book) as src:
        sheet = ET.fromstring(src.read("xl/worksheets/wxele-sheet1.xml"))
        chart = ET.fromstring(src.read(part))
        table = ET.fromstring(src.read("xl/tables/table1.xml"))
    end = int(table.get("ref").split("D")[-1]) - 1
    assert end == {"unique": 3, "append": 5, "paste": 6}[mode], end
    records = {}
    for field, col in fields.items():
        ref = chart.find(f".//{{*}}{kind}Chart/{{*}}ser/{{*}}{field}/{{*}}numRef")
        formula = ref.findtext("{*}f")
        assert formula == f"'売上集計'!${col}$2:${col}${end}", formula
        assert int(ref.find(".//{*}ptCount").get("val")) == end - 1
        points = {int(p.get("idx")): float(p.findtext("{*}v")) for p in ref.findall(".//{*}pt")}
        expected = {i - 2: float(sheet.findtext(f".//{{*}}c[@r='{col}{i}']/{{*}}v"))
                    for i in range(2, end + 1)}
        assert points == expected, (field, points, expected)
        records[field] = list(expected.values())
        print(kind, field, formula, points)
    if len(sys.argv) == 6:
        # The fixture has no legend. Each plotted marker is one closed path
        # made from four cubic arcs, starting at the top of the circle.
        commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
        ops = list(commands(Path(sys.argv[5])))
        markers = []
        for i, op in enumerate(ops):
            if not isinstance(op, bytes) or not op.endswith(b" m"):
                continue
            if not all(isinstance(v, bytes) and v.endswith(b" c") for v in ops[i+1:i+5]):
                continue
            x, top = map(float, op.split()[:2])
            right, y = map(float, ops[i+1].split()[-3:-1])
            radius = right - x
            assert radius > 0 and abs(top - y - radius) < 0.001
            markers.append((x, y, radius))
        assert len(markers) == end - 1, markers
        for axis, field in enumerate(("xVal", "yVal")):
            values = records[field]
            positions = [point[axis] for point in markers]
            low = min(range(len(values)), key=values.__getitem__)
            high = max(range(len(values)), key=values.__getitem__)
            scale = (positions[high] - positions[low]) / (values[high] - values[low])
            assert scale > 0, (field, positions)
            for value, pos in zip(values, positions):
                delta = (value - values[low]) * scale
                assert abs(pos - positions[low] - delta) < 0.01, (field, value, pos)
        weights = records.get("bubbleSize", [1] * len(markers))
        for (_, _, radius), weight in zip(markers, weights):
            assert abs(radius / markers[0][2] - (weight / weights[0]) ** 0.5) < 0.001
        print(kind, "PDF marker centers and radii verified:", len(markers))
else:
    raise ValueError(action)
