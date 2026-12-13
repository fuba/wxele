# Shared by the isolated CSV and Japanese IME workbook scenarios.
# Uses the current app window and temporary input from the calling test.
click() {
    xdotool mousemove --window "$window" "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.5
}
xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right; sleep 0.6
click 1324 182
xdotool key --delay 100 ctrl+Home shift+Down shift+Down shift+Down shift+Right shift+Right
sleep 0.5
# An XLSX table adds a 121 px command group ahead of Sort.
click $((236 + ${table_offset:-0})) 71
click $((236 + ${table_offset:-0})) 92
click $((152 + ${table_offset:-0})) 63
xdotool key ctrl+c
sleep 0.5
actual=$(timeout 3 xclip -selection clipboard -o)
printf '%s\n' "$actual"
test "$actual" = $'氏名\tよみ\t住所\n青木\tあおき\t上海\n佐藤\tさとう\tViệt🦀\n山田\tやまだ\t서울'
xdotool key ctrl+s
sleep 1
cmp "$scratch/input.csv" "$scratch/original"
python3 - "$scratch/book.xlsx" <<'PY'
import sys, zipfile, xml.etree.ElementTree as ET
with zipfile.ZipFile(sys.argv[1]) as book:
    sheet = ET.fromstring(book.read(next(n for n in book.namelist() if n.startswith('xl/worksheets/') and n.endswith('.xml'))))
    shared = []
    if 'xl/sharedStrings.xml' in book.namelist():
        shared = list(ET.fromstring(book.read('xl/sharedStrings.xml')))
    for index, reading in enumerate([None, 'あおき', 'さとう', 'やまだ'], 1):
        c = sheet.find(f".//{{*}}c[@r='A{index}']")
        value = shared[int(c.findtext('{*}v'))] if c.get('t') == 's' else c
        assert value.findtext('.//{*}rPh/{*}t') == reading
PY
"$binary" --export-print "$scratch/book.xlsx" "$scratch/book.pdf" | grep '^1 pages,'
