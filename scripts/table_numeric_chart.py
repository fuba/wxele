"""Check numeric chart series against saved table records, including calculated cells."""
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET
import zipfile

action, filename, kind, mode = sys.argv[1:]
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
            dst.writestr(name, data)
    book.with_suffix(".tmp").replace(book)
elif action == "verify":
    with zipfile.ZipFile(book) as src:
        sheet = ET.fromstring(src.read("xl/worksheets/wxele-sheet1.xml"))
        chart = ET.fromstring(src.read(part))
        table = ET.fromstring(src.read("xl/tables/table1.xml"))
    end = int(table.get("ref").split("D")[-1]) - 1
    assert end == {"unique": 3, "append": 5, "paste": 6}[mode], end
    for field, col in fields.items():
        ref = chart.find(f".//{{*}}{kind}Chart/{{*}}ser/{{*}}{field}/{{*}}numRef")
        formula = ref.findtext("{*}f")
        assert formula == f"'売上集計'!${col}$2:${col}${end}", formula
        assert int(ref.find(".//{*}ptCount").get("val")) == end - 1
        points = {int(p.get("idx")): float(p.findtext("{*}v")) for p in ref.findall(".//{*}pt")}
        expected = {i - 2: float(sheet.findtext(f".//{{*}}c[@r='{col}{i}']/{{*}}v"))
                    for i in range(2, end + 1)}
        assert points == expected, (field, points, expected)
        print(kind, field, formula, points)
else:
    raise ValueError(action)
