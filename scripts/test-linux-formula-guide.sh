#!/usr/bin/env bash
set -euo pipefail
exec xvfb-run -a -s '-screen 0 1600x1050x24 -nolisten tcp' bash -s -- "$@" <<'ISOLATED'
set -euo pipefail
unset WAYLAND_DISPLAY
scratch=$(mktemp -d)
export XDG_STATE_HOME="$scratch/state" XDG_CONFIG_HOME="$scratch/config" ICED_BACKEND=tiny-skia
printf "地域,担当,売上,集計\n東京,佐藤,100,\n大阪,佐藤,200,\n東京,山田,300,\n東京,佐藤,400,\n" >"$scratch/input.csv"
"$1" --open "$scratch/input.csv" --ribbon データ &
app=$!
trap 'kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; rm -rf -- "$scratch"' EXIT
window=$(timeout 15 xdotool search --sync --onlyvisible --pid "$app")
xdotool windowfocus --sync "$window"
xdotool windowsize --sync "$window" 960 600
sleep 1
xdotool key --delay 120 ctrl+Home Right Right Right Down F2
sleep 0.45
paste() {
    printf '%s' "$1" | xclip -selection clipboard -silent 2>"$scratch/clip.log"
    sleep 0.15
    xdotool key ctrl+v
    sleep 0.4
}
# X11 selection ownership can change after the key event completes.
# Wait for the exact payload without repeating any editing or copy command.
expect_copy() {
    local expected=$1 actual='' attempt
    for attempt in {1..25}; do
        sleep 0.12
        actual=$(timeout 1 xclip -selection clipboard -o 2>/dev/null) || continue
        if [[ "$actual" == "$expected" ]]; then
            printf 'Copied %s\n' "$actual"
            return 0
        fi
    done
    printf 'Expected %s, copied %s\n' "$expected" "$actual" >&2
    return 1
}
paste '=ife'
xdotool key Tab
sleep 0.4
if [[ ${2:-} == mouse ]]; then
    paste 'su'
    # In formula mode the rightmost menu holds completion, not quick aggregates.
    for y in 111 184; do
        xdotool mousemove --window "$window" 870 "$y"
        sleep 0.3
        xdotool click 1
        sleep 0.4
    done
else
    paste 'sumifs'
    xdotool key Tab
    sleep 0.4
fi
paste 'C2:C5,A2:A5,"東京",B2:B5,'
paste '"佐藤"),0)'
# Move into IFERROR and back without altering the nested formula.
xdotool key --delay 70 Home Right Right Right Right Right Right Right Right Right End
sleep 0.3
xdotool key --delay 140 Return Up ctrl+c
expect_copy 500
# Reopen a saved edit in D3 and change only its nested function.
xdotool key --delay 140 Down F2
sleep 0.4
paste '=IFERROR(SUM(C2:C5),0)'
xdotool key --delay 140 Return Up F2
sleep 0.4
xdotool key --delay 70 Home Right Right Right Right Right Right Right Right Right shift+Right shift+Right shift+Right
sleep 0.3
paste 'av'
xdotool key Tab
sleep 0.4
# The caret must be inside AVERAGE, before the preserved range.
paste '50,'
xdotool key --delay 140 Return Up ctrl+c
expect_copy 210
# Replace just C2:C5 in =IFERROR(AVERAGE(50,C2:C5),0).
xdotool key --delay 100 F2 End Left Left Left Left shift+Left shift+Left shift+Left shift+Left shift+Left
sleep 0.4
xdotool mousemove --window "$window" 257 221
sleep 0.25
xdotool mousedown 1
sleep 0.25
xdotool mousemove --window "$window" 257 271
sleep 0.35
xdotool mouseup 1
sleep 0.45
xdotool key F4
sleep 0.4
xdotool key --delay 140 Return Up ctrl+c
expect_copy 237.5
xdotool key --delay 150 F2 ctrl+a ctrl+c
expect_copy '=IFERROR(AVERAGE(50,$C$3:$C$5),0)'
xdotool key Escape
sleep 0.4
check_formula() {
    xdotool key --delay 140 Down F2
    sleep 0.4
    paste "$1"
    xdotool key Tab
    sleep 0.4
    paste "$2"
    xdotool key --delay 140 Return Up ctrl+c
    expect_copy "$3"
}
# Repeated salesperson, reverse search and a missing key.
check_formula '=xlo' '"佐藤",B2:B5,C2:C5,0,0,-1)' 400
check_formula '=xlo' '"未登録",B2:B5,C2:C5,"該当なし")' 該当なし
check_formula '=maxi' 'C2:C5,A2:A5,"東京",B2:B5,"山田")' 300
check_formula '=textj' '"・",TRUE,A2,B2)' 東京・佐藤
check_formula '=DAY(eom' 'DATE(2024,2,1),0))' 29
check_formula '=DAY(workday.i' 'DATE(2026,12,11),1,1))' 14
# The cursor must be outside TODAY()/NOW() and inside YEAR() after Tab.
check_formula '=YEAR(tod' ')' "$(date +%Y)"
check_formula '=YEAR(now' ')' "$(date +%Y)"
check_formula '=datedi' 'DATE(2020,4,1),DATE(2026,3,31),"Y")' 5
check_formula '=asc' '"ＡＢＣ１２３")' ABC123
check_formula '=dbc' '"ABC123")' ＡＢＣ１２３
check_formula '=unich' '128512)' 😀
check_formula '=textb' '"東京-本店","-")' 東京
check_formula '=texta' '"東京-本店","-")' 本店
check_formula '=agg' '14,6,C2:C5,2)' 300
check_formula '=agg' '9,6,C2:C5,1/0)' 1000
# Complete nested array functions and copy the resulting scalar values.
check_formula '=SUM(vst' 'C2:C3,C4:C5))' 1000
check_formula '=SUM(tak' 'SORT(C2:C5,1,-1),2))' 700
check_formula '=INDEX(sortb' 'B2:B5,C2:C5,-1),2,1)' 山田
check_formula '=INDEX(textsp' '"東京|中文|서울|Việt|😀","|"),1,4)' Việt
check_formula '=SUM(chooseco' 'B2:C5,2))' 1000
# Complete Japanese terms, including nested calls, and verify calculated values.
check_formula '=合計' 'C2:C5)' 1000
check_formula '=条件合計' 'A2:A5,"東京",C2:C5)' 800
check_formula '=文字数' '"東京")' 2
check_formula '=ROUND(返済額' '0,12,-1200),0)' 100
check_formula '=減価償却' '1200,200,5)' 200
check_formula '=mro' '123,5)' 125
check_formula '=ceiling.m' '123,5)' 125
check_formula '=quartile.i' 'C2:C5,2)' 250
check_formula '=ROUND(標準偏差' 'C2:C5),0)' 129
# With the formula committed, the same spot must offer quick aggregates again.
xdotool key --delay 120 ctrl+Home Right Right Down Down Down Down Down
sleep .45
for y in 111 134; do
    xdotool mousemove --window "$window" 870 "$y"
    sleep .3
    xdotool click 1
    sleep .45
done
xdotool key ctrl+c
expect_copy 250
ISOLATED
