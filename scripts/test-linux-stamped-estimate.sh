#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
binary=$1
scratch=$(mktemp -d)
app=
stop() {
    if [[ -n $app ]]; then
        kill "$app" 2>/dev/null || true
        wait "$app" || true
        app=
    fi
}
trap 'stop; rm -rf -- "$scratch"' EXIT
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
export STAMP_SAVE=revised.xlsx
export OUT="${2:-$scratch}" PATH="$scratch:$PATH"
mkdir -p "$OUT"
OUT=$(realpath "$OUT")
for name in original.xlsx revised.xlsx original.pdf revised.pdf revised.png 見本.png; do
    [[ ! -e "$OUT/$name" && ! -L "$OUT/$name" ]] || exit 1
done
# Synthetic red 見本 test pattern with a transparent center and translucent ink.
python3 - "$OUT/見本.png" <<'PY'
import struct,sys,zlib
def chunk(tag,data):
    return struct.pack(">I",len(data))+tag+data+struct.pack(">I",zlib.crc32(tag+data))
def pixel(x,y):
    r=(2*x-159)**2+(2*y-159)**2
    ink=142**2<=r<=155**2
    if 27<=x<71:
        ink |= (43<=y<99 and (x<32 or x>=66 or any(k<=y<k+5 for k in [43,60,77,94])))
    if 99<=y<=115:
        ink |= abs(x-(42-(y-99)))<=3 or 53<=x<=58 or (y>=111 and 53<=x<=73) or (x>=69 and x<=73 and y>=104)
    ink |= 103<=x<=108 and 40<=y<121
    ink |= 78<=x<=133 and 57<=y<=62 or 90<=x<=121 and 100<=y<=105
    ink |= 62<=y<105 and abs(abs(x-106)-(y-62)*0.66)<3
    return bytes((198,32,38,205 if ink else 0))
raw=b''.join(b'\0'+b''.join(pixel(x,y) for x in range(160)) for y in range(160))
open(sys.argv[1],'xb').write(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack(">IIBBBBB",160,160,8,6,0,0,0))+chunk(b'IDAT',zlib.compress(raw))+chunk(b'IEND',b''))
PY
cat >"$scratch/zenity" <<'PICKER'
#!/bin/sh
for arg do
    if [ "$arg" = "--save" ]; then echo "$OUT/${STAMP_SAVE:-revised.xlsx}"; exit 0; fi
done
echo "$OUT/見本.png"
PICKER
chmod +x "$scratch/zenity"
launch() {
    "$binary" --open "$OUT/${2:-original.xlsx}" --ribbon "$1" &
    app=$!
    window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
    xdotool windowfocus --sync "$window"
    xdotool windowsize --sync "$window" 1460 940
    sleep 1
}
click() {
    xdotool mousemove --window "$window" "$1" "$2" sleep .3 click 1
    sleep .3
}
select_cell() {
    click 62 167
    xdotool key ctrl+a
    xdotool type --delay 85 "$1"
    xdotool key Return
    sleep .5
}
cp examples/見積書.xlsx "$OUT/original.xlsx"
launch 挿入
select_cell C4
click 700 65
sleep 1
xdotool key ctrl+s
sleep 1
stop
"$binary" --inspect "$OUT/original.xlsx" >"$scratch/original.json"
grep -Fq '見本.png' "$scratch/original.json"
"$binary" --export-print "$OUT/original.xlsx" "$OUT/original.pdf" | grep '^1 pages,'
sha256sum "$OUT/original.xlsx" > "$scratch/hash"
launch ホーム
select_cell C14
xdotool type --delay 130 '6'
xdotool key Return
sleep .4
select_cell E14
xdotool type --delay 130 '12000'
xdotool key Return
sleep .4
xdotool key ctrl+shift+s
for i in {1..50}; do
    [[ -s "$OUT/revised.xlsx" ]] && break
    sleep .1
done
sleep .6
stop
sha256sum -c "$scratch/hash"
"$binary" --inspect "$OUT/revised.xlsx" >"$scratch/revised.json"
"$binary" --export-print "$OUT/revised.xlsx" "$OUT/revised.pdf" | grep '^1 pages,'
"$binary" --render "$OUT/revised.xlsx" "$OUT/revised.png" --print-layout
python3 - "$OUT" "$scratch" <<'PY'
import sys,runpy,json,zipfile
from pathlib import Path
out,tmp=map(Path,sys.argv[1:])
commands=runpy.run_path("scripts/compare-business-prints.py")["commands"]
def read(name):
    sheet=json.loads((tmp/(name+".json")).read_text())['content']['Sheets'][0]
    with zipfile.ZipFile(out/(name+'.xlsx')) as z:
        assert (out/'見本.png').read_bytes() in [z.read(k) for k in z.namelist() if k.startswith('xl/media/')]
    ops=list(commands(out/(name+'.pdf')))
    assert ops[1]==b"0 0 595.28 841.89"
    i,=[n for n,x in enumerate(ops) if isinstance(x,tuple) and x[0]=='picture']
    assert ops[i][3] is not None
    matrix=list(map(float,ops[i-1].split()[:-1]))
    text=''.join(op for op in ops if isinstance(op,str))
    print(name,matrix,sheet['cells']['C9']['value'])
    return sheet,(matrix,ops[i]),text
before,seal,original=read('original')
after,printed,edited=read('revised')
assert seal==printed
assert "C4:D6" in after["merges"]
(w,skew_x,skew_y,h,x,y),picture=printed
# A4 in points. Columns A:B total 224 pt, C:D 97 pt, E:F 196 pt.
# Rows 4:6 total 66 pt. The full marker has to fit inside the empty frame.
left=(595.28-517)/2+224
assert skew_x==skew_y==0 and 63<w<66 and abs(w-h)<.02
assert left < x and x+w < left+97, (left,x,w)
assert abs(x+w/2-(left+97/2))<.2
assert 648<y and y+h<716, (y,h)
assert "青葉デザイン株式会社" in edited and "東京都見本区青葉町" in edited
assert '¥143,000' in original and '¥156,200' in edited
for key in ('merges','print','widths','heights','pictures'):
    assert before[key]==after[key],key
for ref,cell in before['cells'].items():
    new=after['cells'][ref]
    assert new['style']==cell['style'],ref
    assert new['input']=={'C14':'6','E14':'12000'}.get(ref,cell['input']),ref
for ref,val in {'C9':'156200','F14':'72000','F23':'142000','F24':'14200','F25':'156200'}.items():
    assert after['cells'][ref]['value']==val,ref
PY
if [[ ${3:-} == xls ]]; then
    source scripts/linux-save-check.sh
    export STAMP_SAVE=legacy.xls
    book="$OUT/$STAMP_SAVE"
    [[ ! -e $book && ! -L $book ]]
    launch ホーム revised.xlsx
    xdotool key ctrl+shift+s
    for i in {1..80}; do [[ -s $book ]] && break; sleep .15; done
    test -s "$book"
    sleep .6
    stop
    launch ホーム legacy.xls
    select_cell C14
    xdotool type --delay 130 '7'
    xdotool key Return
    sleep .5
    save_changed_workbook "$book"
    stop
    "$binary" --inspect "$book" >"$scratch/legacy.json"
    "$binary" --export-print "$book" "$scratch/legacy.pdf" | grep '^1 pages,'
    python3 -B - "$OUT" "$scratch" <<'CHECK'
from pathlib import Path
import json, runpy, sys
out, tmp = map(Path, sys.argv[1:])
raw = (out/"legacy.xls").read_bytes()
# For this small fixture the blip fits in one BIFF record. Check the original
# PNG independently of the app's decoder, plus the required Obj subrecords.
assert raw.count((out/"見本.png").read_bytes()) == 1
obj = raw.index(bytes.fromhex("150012000800"))
assert raw[obj+22:obj+38] == bytes.fromhex("07000200ffff08000200010000000000")
sheet = json.loads((tmp/"legacy.json").read_text())["content"]["Sheets"][0]
assert len(sheet["pictures"]) == 1 and sheet["pictures"][0]["name"] == "見本.png"
assert "C4:D6" in sheet["merges"]
assert sheet["cells"]["F25"]["value"] == "169400"
commands = runpy.run_path("scripts/compare-business-prints.py")["commands"]
def stamp(path):
    ops = list(commands(path))
    assert ops[1] == b"0 0 595.28 841.89"
    i, = [k for k, op in enumerate(ops) if isinstance(op, tuple) and op[0] == "picture"]
    return list(map(float, ops[i-1].split()[:-1])), ops[i]
before, seal = stamp(out/"revised.pdf")
after, printed = stamp(tmp/"legacy.pdf")
assert seal == printed and seal[3] is not None
assert max(abs(a-b) for a,b in zip(before, after)) < .25, (before, after)
print("XLS resave: verified A4, transparency, placement and 169400 total", after)
CHECK
    for ext in xls xlsx; do
        if [[ $ext == xls ]]; then source_book=$OUT/legacy.xls; else source_book=$OUT/revised.xlsx; fi
        dest="$OUT/edited-$ext"
        mkdir "$dest"
        book="$dest/estimate.$ext"
        cp "$source_book" "$book"
        launch ホーム "edited-$ext/estimate.$ext"
        xdotool key --delay 150 ctrl+Home
        xdotool key --delay 125 --repeat 13 Down
        xdotool key --delay 150 Right Right 8 Return
        sleep .5
        xdotool key --delay 300 ctrl+z ctrl+y
        sleep .6
        save_changed_workbook "$book"
        stop
        python3 -B scripts/check-stamped-edit.py "$binary" "$source_book" "$book"
    done
fi
ISOLATED
