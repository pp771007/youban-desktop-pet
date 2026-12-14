#!/bin/sh
# 錄下執行中柚伴的樣子轉成 mp4：換桌寵的過場、講話泡泡、提示框、點心與球這些 --frames 錄不到的。
# Youban.exe --record 存透明底的 PNG 序列（不擷取螢幕，拍不到其他視窗），png-to-mp4.sh 疊底色、裁好。
# 用法（Git Bash，在 repo 根目錄，柚伴要開著，例如 scripts\dev.ps1 restart -Isolated）：
#   sh scripts/record-video.sh [-t 秒數] [-b '#RRGGBB'] [-s 放大倍數] [-o 輸出.mp4] ['<要 --send 的 JSON>' …]
#   例：sh scripts/record-video.sh -t 4 '{"cmd":"switchPet","id":"otter"}'
# 開始錄之後依序送出那些指令；不給就單純錄 -t 秒。

SECS=5
BG='#f2f2f2'
SCALE=1
OUT=.scratch/record-video/record.mp4
# 錄影用的 PNG 固定放這裡，跟 -o 無關：--record 只清掉自己產生的檔（000.png…、done）。
FRAMES=.scratch/record-video/frames
EXE=${YOUBAN_EXE:-target/debug/Youban.exe}
# 跟 petcore 的 record::FPS 一樣。
FPS=25
# 開始錄之後等一下才送指令，影片開頭看得到觸發前的樣子。
LEAD_SECS=0.5
# 錄完之後等存檔最多幾秒。
SAVE_WAIT_SECS=60

while getopts t:b:s:o: opt; do
  case $opt in
    t) SECS=$OPTARG ;;
    b) BG=$OPTARG ;;
    s) SCALE=$OPTARG ;;
    o) OUT=$OPTARG ;;
    *) sed -n 4,7p "$0"; exit 2 ;;
  esac
done
shift $((OPTIND - 1))

command -v ffmpeg >/dev/null || { echo "ffmpeg not found on PATH"; exit 1; }
[ -x "$EXE" ] || { echo "not built: $EXE (cargo build first)"; exit 1; }

mkdir -p "$(dirname "$OUT")"
"$EXE" --record "$(cygpath -w "$FRAMES")" "$SECS" || { echo "is Youban running?"; exit 1; }
sleep $LEAD_SECS
for cmd in "$@"; do
  "$EXE" --send "$cmd" || exit 1
done

limit=$((${SECS%.*} + SAVE_WAIT_SECS))
waited=0
while [ ! -f "$FRAMES/done" ]; do
  [ $waited -ge $limit ] && { echo "timed out waiting for $FRAMES/done; see petcore.log"; exit 1; }
  sleep 1
  waited=$((waited + 1))
done
sh "$(dirname "$0")/png-to-mp4.sh" "$FRAMES" "$OUT" "$BG" "$SCALE" $FPS
