#!/bin/sh
# 把桌寵的動作轉成 mp4 給人看（動態看逐格圖看不出來）：Youban.exe --frames 輸出 25fps 的 PNG 序列，
# ffmpeg 疊到純色底、裁到桌寵實際動到的範圍，一個動作一支影片。
# 用法（Git Bash，在 repo 根目錄；要先 cargo build）：
#   sh scripts/frames-video.sh [-a 動作名稱的一段] [-p 桌寵資料夾名] [-b '#RRGGBB'] [-s 放大倍數] [-o 輸出資料夾]
#   例：sh scripts/frames-video.sh -a leap -p capybara -s 2
# 動作名稱看 crates/petcore/src/preview.rs 的 scripts()（01-idle、22-leap-across…）；不給 -a 就全部（要一分多鐘）。

ACTION=
PET=
BG='#f2f2f2'
SCALE=1
OUT=.scratch/frames-video
EXE=${YOUBAN_EXE:-target/debug/Youban.exe}
DPI=96
FPS=25
# 裁切範圍四周留白（像素，偶數：mp4 的寬高要是偶數）。
MARGIN=16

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
[ -x "$EXE" ] || { echo "not built: $EXE (cargo build first)"; exit 1; }

FRAMES="$OUT/frames"
rm -rf "$FRAMES"
mkdir -p "$FRAMES"
# Youban.exe 要 Windows 路徑。
"$EXE" --frames "$(cygpath -w "$FRAMES")" "$DPI" "$PET" "$ACTION" || exit 1

found=0
for dir in "$FRAMES"/*/; do
  [ -d "$dir" ] || continue
  name=$(basename "$dir")
  # 每一格不透明的地方合起來的範圍：alpha 拿出來當亮度，cropdetect 不重設就是一路累積的最大範圍。
  crop=$(ffmpeg -hide_banner -nostats -framerate $FPS -i "$dir/%03d.png" \
    -vf "alphaextract,cropdetect=limit=0:round=2:reset=0" -f null - 2>&1 \
    | grep -o 'crop=[0-9:]*' | tail -1 | cut -d= -f2)
  [ -n "$crop" ] || { echo "$name: nothing drawn, skipped"; continue; }
  IFS=: read -r w h x y <<EOF
$crop
EOF
  # 舞台大小：留白不能超出去。
  stage=$(ffprobe -v error -select_streams v -show_entries stream=width,height -of csv=p=0 "$dir/000.png")
  sw=${stage%,*}; sh=${stage#*,}
  x=$((x - MARGIN)); [ $x -lt 0 ] && x=0
  y=$((y - MARGIN)); [ $y -lt 0 ] && y=0
  w=$((w + 2 * MARGIN)); [ $((x + w)) -gt "$sw" ] && w=$((sw - x))
  h=$((h + 2 * MARGIN)); [ $((y + h)) -gt "$sh" ] && h=$((sh - y))
  w=$((w / 2 * 2)); h=$((h / 2 * 2))
  ffmpeg -hide_banner -loglevel error -y -framerate $FPS -i "$dir/%03d.png" \
    -filter_complex "[0]crop=$w:$h:$x:$y:exact=1[fg];color=c=$BG:s=${w}x$h:r=$FPS[bg];[bg][fg]overlay=shortest=1,scale=iw*$SCALE:ih*$SCALE:flags=lanczos,format=yuv420p" \
    -c:v libx264 -crf 18 "$OUT/$name.mp4" || { rm -f "$OUT/$name.mp4"; exit 1; }
  echo "$OUT/$name.mp4"
  found=1
done
[ $found = 1 ] || { echo "no action matches '$ACTION'"; exit 1; }
