#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export PATH="$scratch:$PATH" TABLE_TEST_OUTPUT="$scratch"
export BOOK_EXT=${4:-xlsx}
[[ $BOOK_EXT == xls || $BOOK_EXT == xlsx ]] || exit 2
# Supply only the filenames. The application still handles all file I/O.
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    case "$arg" in
        --filename=*.xlsx) echo "$TABLE_TEST_OUTPUT/book.$BOOK_EXT"; exit 0 ;;
        --filename=*.pdf) echo "$TABLE_TEST_OUTPUT/preview.pdf"; exit 0 ;;
    esac
done
exit 1
PICKER
chmod +x "$scratch/zenity"
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
launch() {
    "$binary" --open "$@" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
keys() {
    xdotool key --delay 160 "$@"
    sleep 0.35
}
if [[ ${2:-} == center ]]; then
    printf '東京,大阪\n100,200\n' >"$scratch/source.csv"
else
python3 - "$scratch/source.csv" <<'PY'
import csv,sys
with open(sys.argv[1],"w",encoding="utf8",newline="") as file:
    writer = csv.writer(file)
    writer.writerow([f"項目{i}" for i in range(1, 11)])
    for row in range(1, 131):
        writer.writerow([f"R{row:03}C{col:02}" for col in range(1, 11)])
PY
fi
launch "$scratch/source.csv" --ribbon "ページ レイアウト"
book="$scratch/book.$BOOK_EXT"
route=${2:-layout}
fixtures=${3:-}
if [[ -n $fixtures ]]; then mkdir -- "$fixtures"; fi
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.3
    xdotool click 1
    sleep 0.6
}
if [[ $route == selection || $route == selection-titles || $route == selection-paper ]]; then
    keys ctrl+s
    sleep .8
    stop
    sha256sum "$book" > "$scratch/before"
    launch "$book"
    keys ctrl+Home ctrl+shift+End ctrl+p
    sleep .8
    click 890 29
    click 940 140
    if [[ $route == selection-paper ]]; then
        click 1265 29
        click 105 28
        for attempt in {1..60}; do
            [[ -s $scratch/preview.pdf ]] && break
            sleep .15
        done
        "$binary" --export-print "$book" "$scratch/original.pdf" --selection A1:J131
        python3 - "$scratch" <<'CHECK_PAPER'
from pathlib import Path
import re, sys
for name, landscape in [("original", False), ("preview", True)]:
    data = (Path(sys.argv[1]) / (name + ".pdf")).read_bytes()
    boxes = re.findall(rb"/MediaBox\s*\[0(?:\.0+)? 0(?:\.0+)? ([0-9.]+) ([0-9.]+)\]", data)
    assert boxes and all((float(w) > float(h)) == landscape for w, h in boxes), (name, boxes)
    print(name, len(boxes), "pages", boxes[0])
CHECK_PAPER
        sha256sum -c "$scratch/before"
        exit 0
    fi
    if [[ $route == selection-titles ]]; then
        click 790 79
        click 790 136
        click 973 79
        click 973 136
        click 105 28
        for attempt in {1..60}; do
            [[ -s $scratch/preview.pdf ]] && break
            sleep .15
        done
        for area in A1:J131 B4:J131; do
            "$binary" --export-print "$book" "$scratch/$area.pdf" --selection "$area" \
                --selection-repeat-rows 1 --selection-repeat-columns 1
        done
        python3 - "$scratch" "$binary" "$book" <<'CHECK_TITLES'
from pathlib import Path
import runpy, sys
root = Path(sys.argv[1])
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
def read(name):
    return ["".join(op for op in p if isinstance(op, str)) for p in pages(root / (name+".pdf"))]
printed = read("preview")
assert printed == read("A1:J131"), [s[:45] for s in printed]
assert len(printed) >= 4 and all(s.count("項目1項目") == 1 for s in printed)
assert printed[-1].endswith("R130C10") and "R130C01" in printed[-1]
offset = read("B4:J131")
assert len(offset) >= 4 and all(s.startswith("R003C02") for s in offset)
assert all("C01" not in s and "項目" not in s for s in offset)
assert "R130C02" in offset[-1] and offset[-1].endswith("R130C10")
print("Repeated selection titles verified on", len(printed), "and", len(offset), "pages")
book = Path(sys.argv[3])
if book.suffix == ".xlsx":
    import subprocess, zipfile
    from xml.etree import ElementTree as ET
    hidden = root / "hidden.xlsx"
    with zipfile.ZipFile(book) as src, zipfile.ZipFile(hidden, "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/worksheets/wxele-sheet1.xml":
                ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
                ET.register_namespace("", ns)
                sheet = ET.fromstring(data)
                rows = sheet.find(f"{{{ns}}}sheetData")
                for n in (4, 6):
                    rows.find(f'{{{ns}}}row[@r="{n}"]').set("hidden", "1")
                cols = ET.Element(f"{{{ns}}}cols")
                sheet.insert(list(sheet).index(rows), cols)
                for n in ("2", "4"):
                    ET.SubElement(cols, f"{{{ns}}}col", min=n, max=n, hidden="1")
                ET.SubElement(cols, f"{{{ns}}}col", min="6", max="10", width="22", customWidth="1")
                data = ET.tostring(sheet, encoding="utf-8")
            dst.writestr(name, data)
    export = [sys.argv[2], "--export-print", hidden]
    subprocess.run(export + [root / "visible.pdf", "--selection", "B4:J131",
                   "--selection-repeat-rows", "2", "--selection-repeat-columns", "2"], check=True)
    visible = read("visible")
    assert len(visible) >= 4 and visible[-1].endswith("R130C10")
    for page in visible:
        for title in ("R004C03", "R004C05", "R006C03", "R006C05"):
            assert page.count(title) == 1, (title, page[:90])
        assert not any(x in page for x in ("R003C", "R005C", "C01", "C02", "C04", "項目"))
    for axis in ("rows", "columns"):
        invalid = root / "invalid.pdf"
        result = subprocess.run(export + [invalid, "--selection", "B4:E7",
                                "--selection-repeat-" + axis, "2"], capture_output=True)
        assert result.returncode and not invalid.exists(), axis
    print("Visible selection titles verified on", len(visible), "pages")


    # Break after row 21 and column G. Rows 22 and 23 have no paper height.
    manual = root / "manual.xlsx"
    with zipfile.ZipFile(hidden) as src, zipfile.ZipFile(manual, "w") as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/worksheets/wxele-sheet1.xml":
                sheet = ET.fromstring(data)
                rows = sheet.find(f"{{{ns}}}sheetData")
                for n in (22, 23):
                    rows.find(f'{{{ns}}}row[@r="{n}"]').set("hidden", "1")
                for axis, end, limit in (("row", "21", "16383"), ("col", "7", "1048575")):
                    breaks = ET.SubElement(sheet, f"{{{ns}}}{axis}Breaks", count="1", manualBreakCount="1")
                    ET.SubElement(breaks, f"{{{ns}}}brk", id=end, min="0", max=limit, man="1")
                data = ET.tostring(sheet, encoding="utf-8")
            dst.writestr(name, data)
    subprocess.run([sys.argv[2], "--export-print", manual, root / "manual.pdf",
                    "--selection", "B4:J131", "--selection-repeat-rows", "2",
                    "--selection-repeat-columns", "2"], check=True)
    printed = read("manual")
    # Fixture labels have the physical row number minus one. Verify every cell,
    # including all repeated title intersections, in down-then-over page order.
    expected = []
    for columns in ((3, 5, 6, 7), (3, 5, 8, 9, 10)):
        for first, last in ((7, 20), (23, 58), (59, 94), (95, 130)):
            expected.append("".join(f"R{r:03}C{c:02}" for r in (4, 6, *range(first, last + 1))
                                    for c in columns))
    assert printed == expected, [(s[:45], s[-14:]) for s in printed]
    print("Manual breaks with hidden rows and repeated titles verified on", len(printed), "pages")
CHECK_TITLES
        sha256sum -c "$scratch/before"
        exit 0
    fi
    for mode in sheet width page; do
        if [[ $mode != sheet ]]; then
            click 1190 30
            if [[ $mode == width ]]; then click 1190 115; else click 1190 143; fi
        fi
        click 105 28
        for attempt in {1..60}; do
            [[ -s $scratch/preview.pdf ]] && break
            sleep .15
        done
        mv "$scratch/preview.pdf" "$scratch/$mode.pdf"
        "$binary" --export-print "$book" "$scratch/$mode-cli.pdf" --selection A1:J131 --selection-scale "$mode"
    done
    sha256sum -c "$scratch/before"
    python3 - "$scratch" <<'CHECK_SELECTION'
from pathlib import Path
import runpy, sys
pages = runpy.run_path("scripts/compare-business-prints.py")["print_pages"]
root = Path(sys.argv[1])
counts = []
for mode in ("sheet", "width", "page"):
    preview = pages(root / (mode + ".pdf"))
    direct = pages(root / (mode + "-cli.pdf"))
    if (root / "book.xls").exists():
        # Use the same BIFF8 column rounding bound as the sheet-scale test.
        delta = 0.
        for left, right in zip(preview, direct, strict=True):
            for a, b in zip(left, right, strict=True):
                if a == b:
                    continue
                assert isinstance(a, bytes) and isinstance(b, bytes), (a, b)
                for x, y in zip(a.split(), b.split(), strict=True):
                    if x != y:
                        delta = max(delta, abs(float(x) - float(y)))
        assert delta <= 0.02, (mode, delta)
        print(mode, "maximum XLS difference", delta)
    else:
        assert preview == direct, (mode, len(preview), len(direct))
    printed = "".join(op for page in preview for op in page if isinstance(op, str))
    assert "R001C01" in printed and "R130C10" in printed, mode
    counts.append(len(preview))
assert counts[0] > counts[1] > counts[2] == 1, counts
print("Selection output verified", counts)
CHECK_SELECTION
    if [[ -n $fixtures ]]; then cp -- "$book" "$fixtures/selection.$BOOK_EXT"; fi
    exit 0
fi
check_print() {
    if [[ $route != layout ]]; then
        keys ctrl+p
        sleep 0.7
        if [[ $route == titles ]]; then
            case "$2" in
                rows) click 696 79; click 696 137 ;;
                both) click 875 79; click 875 137 ;;
                columns) click 696 79; click 696 107 ;;
                off) click 875 79; click 875 107 ;;
            esac
        elif [[ $route == center ]]; then
            case "$2" in
                horizontal|vertical) click 191 79 ;;
                both|off) click 279 79 ;;
            esac
        else
            # Select stock before changing the fit setting.
            if [[ $route == paper ]]; then
                case "$2" in
                    wide) click 92 79; click 92 142 ;;
                    one) click 92 79; click 92 110 ;;
                    actual) click 1160 29; click 1160 123 ;;
                esac
            fi
            if [[ $route == orientation ]]; then
                case "$2" in
                    wide) click 1395 29 ;;
                    actual) click 1025 29 ;;
                esac
            fi
            # Page navigation disappears when the previous fit leaves just one page.
            if [[ $2 == actual ]]; then click 945 30; else click 1302 30; fi
            case "$2" in
                actual) click 945 60 ;;
                wide) click 1302 86 ;;
                one) click 1302 117 ;;
            esac
            sleep 0.8
            if [[ $route == margins && $2 != one ]]; then
                click 380 79
                if [[ $2 == wide ]]; then click 380 221; else click 380 110; fi
            fi
        fi
        export_file="$scratch/preview.pdf"
        click 105 28
        for attempt in {1..60}; do
            [[ -s $export_file ]] && break
            sleep 0.15
        done
        mv "$export_file" "$scratch/$2.pdf"
        keys ctrl+p
    else
        click "$1" 83
    fi
    keys ctrl+s
    sleep 0.7
    "$binary" --inspect "$book" >"$scratch/saved.json"
    "$binary" --export-print "$book" "$scratch/print.pdf"
    if [[ $route != layout && $BOOK_EXT == xlsx ]]; then cmp "$scratch/$2.pdf" "$scratch/print.pdf"; fi
    python3 - "$scratch" "$2" "$route" "$BOOK_EXT" <<'PY'
import json, pathlib, re, runpy, sys
root = pathlib.Path(sys.argv[1])
mode = sys.argv[2]
settings = json.loads((root / "saved.json").read_text())["content"]["Sheets"][0]["print"]
checks = runpy.run_path('scripts/compare-business-prints.py')
commands = checks['commands']
if sys.argv[3] == "margins":
    expected = (10 if mode == "actual" else 25) * 72 / 25.4
    margins = settings.get("margins") or dict.fromkeys(("left","right","top","bottom"), settings["margin"])
    for side in ("left","right","top","bottom"):
        assert abs(margins[side] - expected) < 0.001, margins
    # The first clip rectangle on each PDF page bounds the sheet body.
    stream = iter(commands(root/"print.pdf"))
    for op in stream:
        if isinstance(op,tuple) and op[0] == "page":
            _,_,w,h = map(float,next(stream).split())
            assert next(stream) == b"q"
            x,y,dx,dy,rect = next(stream).split()
            assert rect == b"re"
            edges = [float(x),float(y),w-float(x)-float(dx),h-float(y)-float(dy)]
            assert all(abs(edge-expected) < 0.01 for edge in edges), edges
    print("All four PDF margins (pt):", edges)
if sys.argv[4] == "xls":
    assert (root / "book.xls").read_bytes()[:8] == bytes.fromhex("d0cf11e0a1b11ae1")
    if sys.argv[3] != "layout":
        # BIFF8 stores widths in 1/256 digit units. Compare every draw and
        # require exact text and page breaks even when positions round.
        delta = 0.
        for a,b in zip(commands(root/f"{mode}.pdf"), commands(root/"print.pdf"), strict=True):
            if a == b:
                continue
            assert isinstance(a, bytes) and isinstance(b, bytes), (a,b)
            for x,y in zip(a.split(), b.split(), strict=True):
                if x != y:
                    assert abs(float(x)-float(y)) <= 0.02, (a,b)
                    delta = max(delta, abs(float(x)-float(y)))
        print("Maximum BIFF8 coordinate change (pt):", delta)
if sys.argv[3] == "center":
    horizontal = mode in ("horizontal", "both")
    vertical = mode in ("vertical", "both")
    assert settings["center_horizontal"] == horizontal, settings
    assert settings["center_vertical"] == vertical, settings
    checks["check_center"](mode, list(commands(root/"print.pdf")))
    sys.exit(0)
if sys.argv[3] == "titles":
    repeat_rows = mode in ("rows", "both")
    repeat_columns = mode in ("columns", "both")
    assert settings["repeat_rows"] == ("1:1" if repeat_rows else ""), settings
    assert settings["repeat_columns"] == ("A:A" if repeat_columns else ""), settings
    checks["check_titles"](mode, list(commands(root/"print.pdf")))
    sys.exit(0)
landscape = sys.argv[3] == "orientation" and mode != "actual"
assert settings["landscape"] == landscape, settings
media = re.findall(rb"/MediaBox\s*\[0(?:\.0+)? 0(?:\.0+)? ([0-9.]+) ([0-9.]+)\]", (root/"print.pdf").read_bytes())
assert media and all((float(w) > float(h)) == landscape for w,h in media), media
if sys.argv[3] == "paper":
    stock, width, height = {
        "wide": ("A3", 841.89, 1190.55),
        "one": ("A4", 595.28, 841.89),
        "actual": ("A5", 419.53, 595.28),
    }[mode]
    assert settings["paper"] == stock, settings
    assert all(abs(float(w)-width)<0.1 and abs(float(h)-height)<0.1 for w,h in media), media
print("Page dimensions:", media[0])
print(mode,settings['fit_width'],settings.get('fit_pages'),settings['scale'])
assert settings['fit_width'] == (mode != 'actual')
if mode != 'actual':
    assert settings['fit_pages'] == [1, int(mode == 'one')]
else:
    assert settings['scale'] == 1
pages = []
for item in commands(root/'print.pdf'):
    if isinstance(item,tuple) and item[0]=='page':
        pages.append([])
    elif isinstance(item,str):
        pages[-1].append(item)
rows = [re.findall(r'R(\d{3})C(\d{2})', ''.join(page)) for page in pages]
assert sorted(pair for page in rows for pair in page) == [
    (f"{r:03}", f"{c:02}") for r in range(1,131) for c in range(1,11)]
if mode == 'one':
    assert len(rows) == 1
elif mode == 'wide':
    assert len(rows) > 1
    for page in rows:
        assert {col for _,col in page} == {f"{c:02}" for c in range(1,11)}
else:
    assert len(rows) > 1 and len({col for _,col in rows[0]}) < 10
PY
    if [[ -n $fixtures ]]; then cp -- "$book" "$fixtures/fit-$2.$BOOK_EXT"; fi
}
if [[ $route == titles ]]; then
    for mode in rows both columns off; do check_print 0 "$mode"; done
    exit 0
fi
if [[ $route == center ]]; then
    for mode in horizontal both vertical off; do check_print 0 "$mode"; done
    exit 0
fi
check_print 647 wide
check_print 732 one
check_print 553 actual
ISOLATED
