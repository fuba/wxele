"""Combination chart fixture shared by the isolated Linux and Windows checks."""
from pathlib import Path
import re
import runpy
import sys
import xml.etree.ElementTree as ET
import zipfile

import table_sales_fixture


def create(book, categories="combo"):
    tmp = book.with_suffix(".tmp")
    with zipfile.ZipFile(book) as src, zipfile.ZipFile(tmp, "x") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/charts/wxele-chart0-0.xml":
                xml = data.decode()
                if categories == "ordinal":
                    xml = re.sub("<c:cat>.*?</c:cat>", "", xml, flags=re.S)
                elif categories == "hierarchy":
                    labels = ('<c:cat><c:multiLvlStrRef><c:f>売上集計!$A$2:$B$4</c:f>'
                              '<c:multiLvlStrCache><c:ptCount val="3"/><c:lvl/><c:lvl/>'
                              '</c:multiLvlStrCache></c:multiLvlStrRef></c:cat>')
                    xml = re.sub("<c:cat>.*?</c:cat>", labels, xml, flags=re.S)
                last = re.findall("<c:ser>.*?</c:ser>", xml, re.S)[-1]
                line = ('<c:lineChart><c:grouping val="standard"/>' + last +
                        '<c:axId val="10"/><c:axId val="20"/></c:lineChart>')
                data = xml.replace(last, "").replace("</c:barChart>", "</c:barChart>" + line).encode()
            dst.writestr(name, data)
    tmp.replace(book)


def verify(book, mode, pdf, categories="combo"):
    table_sales_fixture.verify(book, mode, categories)
    with zipfile.ZipFile(book) as src:
        chart = ET.fromstring(src.read("xl/charts/wxele-chart0-0.xml"))
    for group, ids in [("barChart", ["0", "1"]), ("lineChart", ["2"])]:
        node = chart.find(".//{*}" + group)
        assert node is not None, group
        assert [a.get("val") for a in node.findall("{*}axId")] == ["10", "20"]
        assert [s.find("{*}idx").get("val") for s in node.findall("{*}ser")] == ids
    commands = runpy.run_path(str(Path(__file__).with_name("compare-business-prints.py")))["commands"]
    ops = list(commands(pdf))
    text = "".join(op for op in ops if isinstance(op, str))
    # A category label alone does not prove the line reaches the new record.
    # Check every plotted segment against the amount cache and the zero axis.
    amounts = [float(pt.findtext("{*}v")) for pt in
               chart.findall(".//{*}lineChart/{*}ser/{*}val/{*}numRef/{*}numCache/{*}pt")]
    segments = []
    zero = None
    for i, op in enumerate(ops[:-3]):
        if not isinstance(op, bytes) or not op.endswith(b" m") or ops[i+2] != b"S":
            continue
        if not isinstance(ops[i+1], bytes) or not ops[i+1].endswith(b" l"):
            continue
        x, y = map(float, op.split()[:2])
        x2, y2 = map(float, ops[i+1].split()[:2])
        if y == y2 and x2 - x > 100:
            zero = min(y, zero) if zero is not None else y
        if x2 > x and y != y2:
            segments.append(((x, y), (x2, y2)))
    assert zero is not None and len(segments) == len(amounts) - 1, segments
    step = segments[0][1][0] - segments[0][0][0]
    scale = (segments[0][0][1] - zero) / amounts[0]
    assert scale > 0
    for index, (start, end) in enumerate(segments):
        assert not index or start == segments[index-1][1]
        assert abs(end[0] - start[0] - step) < 0.01
        assert abs(end[1] - zero - scale * amounts[index+1]) < 0.01, (end, amounts)
    print("Verified", len(amounts), "line points in PDF")
    print("Combination chart:", text)
    if categories == "ordinal":
        labels = "".join(str(i+1) for i in range(len(amounts)))
        assert labels + "数量" in text and "日本語" not in text, text
        return
    assert "販売実績" not in text and "日本語" in text and "Tiếng Việt" in text
    assert ("中文" in text) == (mode != "unique")
    if mode == "paste":
        assert "東京" in text and "Việt 🦀" in text
    elif mode == "append":
        label = next((v.text for v in chart.findall(".//{*}lineChart/{*}ser/{*}cat//{*}pt[@idx='3']/{*}v")
                      if (v.text or "").casefold() == "sales"), None)
        assert label and label.casefold() == "sales" and label in text, (label, text)


if __name__ == "__main__":
    if sys.argv[1] == "create":
        create(Path(sys.argv[2]), sys.argv[-1])
    elif sys.argv[1] == "verify":
        verify(Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]), sys.argv[-1])
    else:
        raise ValueError(sys.argv[1])
