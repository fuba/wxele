# Shared by the isolated CSV and Japanese IME workbook scenarios.
# Uses the current app window and temporary input from the calling test.
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.5
}
xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right; sleep 0.6
# A two-column selection shows 右列からルビ before the single-cell command.
if [[ ${height:-940} == 720 ]]; then
    click 1154 111
else
    click 1154 158
fi
xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right shift+Right
sleep 0.5
# An XLSX table adds a 121 px command group ahead of Sort.
click $((236 + ${table_offset:-0})) 71
if [[ ${height:-940} == 720 ]]; then
    click $((295 + ${table_offset:-0})) 71
else
    click $((236 + ${table_offset:-0})) 92
fi
click $((152 + ${table_offset:-0})) 63
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf '%s\n' "$actual"
if [[ ${roster_mode:-basic} == kana ]]; then
    test "$actual" = $'氏名\tよみ\t住所\n高野\tｺｰﾉ\t上海\n小松\tこまつ\t서울\n鈴木\tすゞき\tViệt🦀'
elif [[ ${roster_mode:-basic} == names ]]; then
    test "$actual" = $'氏名\tよみ\t住所\n青木　優\tあおき ゆう\t上海\n佐藤 一郎\tさとう　いちろう\tViệt🦀\n山田　花子\tやまだ はなこ\t서울'
else
    test "$actual" = $'氏名\tよみ\t住所\n青木\tあおき\t上海\n佐藤\tさとう\tViệt🦀\n山田\tやまだ\t서울'
fi
xdotool key ctrl+s
sleep 1
cmp "$scratch/input.csv" "$scratch/original"
python3 - "$scratch/book.xlsx" "${roster_mode:-basic}" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read(next(n for n in book.namelist() if n.startswith('xl/worksheets/') and n.endswith('.xml'))))
    if sys.argv[2] == "names":
        assert any(int(col.get("min")) <= 2 <= int(col.get("max")) and col.get("bestFit") == "1" and float(col.get("width")) > 12 for col in sheet.findall(".//{*}col"))
    shared = []
    if 'xl/sharedStrings.xml' in book.namelist():
        shared = list(ET.fromstring(book.read('xl/sharedStrings.xml')))
    readings = ['ｺｰﾉ', 'こまつ', 'すゞき'] if sys.argv[2] == 'kana' else ['あおき', 'さとう', 'やまだ']
    for index, reading in enumerate([None, *readings], 1):
        c = sheet.find(f".//{{*}}c[@r='A{index}']")
        value = shared[int(c.findtext('{*}v'))] if c.get('t') == 's' else c
        runs = value.findall('.//{*}rPh')
        assert [r.findtext('{*}t') for r in runs][:1] == ([reading] if reading else [])
        if sys.argv[2] == "names" and reading:
            given = [None, None, 'ゆう', 'いちろう', 'はなこ'][index]
            assert [(r.get('sb'), r.get('eb'), r.findtext('{*}t')) for r in runs] == [
                ('0', '2', reading), ('3', '4' if index == 2 else '5', given)]
PY
"$binary" --export-print "$scratch/book.xlsx" "$scratch/book.pdf" | grep '^1 pages,'
