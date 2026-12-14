#!/bin/sh
# 讓執行中的桌寵把每個動作輪流演一遍，用來看動作、大小有沒有怪（不用等牠剛好做到）。
# 用法（Git Bash，在 repo 根目錄）：sh scripts/demo-all.sh [輪數，預設 1] [Youban.exe，預設 debug 版]
# 要從 Git Bash 跑：Windows PowerShell 5.1 會把 JSON 的雙引號吃掉。
# 「提醒」沒排進來：它要跳出一張提醒框才會演。

ROUNDS=${1:-1}
EXE=${2:-target/debug/Youban.exe}
# 拎起來放手時抬多高（像素）：要比地面高才會掉。
LIFT=300

send() { "$EXE" --send "$1" || exit 1; }
step() {
  echo "$1"
  send "$2"
  sleep "$3"
}
drop() {
  # 從牠現在站的地方往上拎，放手讓牠掉下來（座標跟著螢幕配置走，不能寫死）。
  # 狀態裡的球、視窗清單也有 x、y，要照 JSON 讀最外層那組。
  pos=$("$EXE" --status | node -e "let s = ''; process.stdin.on('data', (d) => (s += d)).on('end', () => { const j = JSON.parse(s); console.log(j.x, j.y - $LIFT); });") || exit 1
  x=${pos% *}
  y=${pos#* }
  step drop "{\"cmd\":\"drop\",\"x\":$x,\"y\":$y}" 5
}

i=1
while [ "$i" -le "$ROUNDS" ]; do
  echo "== round $i =="
  step idle '{"cmd":"demo","variant":"default"}' 2
  step chew '{"cmd":"demo","variant":"chew"}' 5
  step scratch '{"cmd":"demo","variant":"scratch"}' 4
  step idle '{"cmd":"demo","variant":"default"}' 2
  step hop '{"cmd":"demo","name":"hop"}' 3
  step look '{"cmd":"demo","name":"look"}' 4
  step petted '{"cmd":"demo","name":"petted"}' 4
  step talk '{"cmd":"demo","name":"talk"}' 4
  step sit '{"cmd":"demo","name":"sit"}' 5
  step doze '{"cmd":"demo","name":"doze"}' 5
  step yawn '{"cmd":"demo","name":"yawn"}' 4
  step sleep '{"cmd":"demo","name":"sleep"}' 6
  step stretch '{"cmd":"demo","name":"stretch"}' 4
  step dizzy '{"cmd":"demo","name":"dizzy"}' 5
  step walk '{"cmd":"demo","name":"walk"}' 4
  step eat '{"cmd":"toy","kind":"food"}' 10
  drop
  step climb '{"cmd":"demo","name":"climb"}' 8
  i=$((i + 1))
done
step idle '{"cmd":"demo","variant":"default"}' 1
