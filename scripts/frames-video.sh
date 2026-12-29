#!/bin/sh
# 把桌寵的動作轉成 mp4 給人看（動態看逐格圖看不出來）：先輸出 25fps 的 PNG 序列，
# 再用 ffmpeg 疊到純色底、裁到桌寵實際動到的範圍，一個動作一支影片。
# 用法（在 repo 根目錄；Windows 用 Git Bash、要先 cargo build，其他系統要先 cargo build --release -p petplay、一定要給 -p）：
#   sh scripts/frames-video.sh [-a 動作名稱的一段] [-p 桌寵資料夾名] [-b '#RRGGBB'] [-s 放大倍數] [-o 輸出資料夾]
#   例：sh scripts/frames-video.sh -a leap -p capybara -s 2
# 動作名稱看 crates/petsim/src/stage.rs 的 scripts()（01-idle、22-leap-across…）；不給 -a 就全部（要一分多鐘）。
# Windows 用柚伴自己畫（Youban.exe --frames），其他系統用 petplay：演的是同一份程式，只有把圖貼上去那步不同。
# 小蟲、撞牆的紅光、抽籤是柚伴才有的，petplay 不演。

ACTION=
PET=
BG='#f2f2f2'
SCALE=1
OUT=.scratch/frames-video
case $(uname -s) in
  MINGW* | MSYS* | CYGWIN*) ENGINE=1; EXE=${YOUBAN_EXE:-target/debug/Youban.exe}; BUILD='cargo build' ;;
  *) ENGINE=; EXE=${PETPLAY:-target/release/petplay}; BUILD='cargo build --release -p petplay' ;;
esac
DPI=96
FPS=25

while getopts a:p:b:s:o: opt; do
  case $opt in
    a) ACTION=$OPTARG ;;
    p) PET=$OPTARG ;;
    b) BG=$OPTARG ;;
    s) SCALE=$OPTARG ;;
    o) OUT=$OPTARG ;;
    *) sed -n 4,7p "$0"; exit 2 ;;
  esac
done

command -v ffmpeg >/dev/null || { echo "ffmpeg not found on PATH"; exit 1; }
[ -x "$EXE" ] || { echo "not built: $EXE ($BUILD first)"; exit 1; }
[ -n "$ENGINE$PET" ] || { echo "which pet? add -p <folder name in pets/>"; exit 2; }

FRAMES="$OUT/frames"
rm -rf "$FRAMES"
mkdir -p "$FRAMES"
if [ -n "$ENGINE" ]; then
  # Youban.exe 要 Windows 路徑。
  "$EXE" --frames "$(cygpath -w "$FRAMES")" "$DPI" "$PET" "$ACTION" || exit 1
else
  "$EXE" "pets/$PET" "$FRAMES" "$ACTION" --dpi "$DPI" || exit 1
fi

found=0
for dir in "$FRAMES"/*/; do
  [ -d "$dir" ] || continue
  name=$(basename "$dir")
  sh "$(dirname "$0")/png-to-mp4.sh" "$dir" "$OUT/$name.mp4" "$BG" "$SCALE" $FPS
  case $? in
    0) ;;
    3) continue ;;
    *) exit 1 ;;
  esac
  found=1
done
[ $found = 1 ] || { echo "no action matches '$ACTION'"; exit 1; }
