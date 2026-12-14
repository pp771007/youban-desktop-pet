#!/bin/sh
# 透明底的 PNG 序列（000.png、001.png…）→ mp4：疊到純色底、裁到每一格畫到的東西合起來的範圍。
# frames-video.sh 與 record-video.sh 共用。
# 用法：sh scripts/png-to-mp4.sh <PNG 資料夾> <輸出.mp4> [底色 '#RRGGBB'] [放大倍數] [每秒幾格]

DIR=$1
OUT=$2
BG=${3:-'#f2f2f2'}
SCALE=${4:-1}
FPS=${5:-25}
# 裁切範圍四周留白（像素，偶數：mp4 的寬高要是偶數）。
MARGIN=16

[ -n "$OUT" ] || { sed -n 4p "$0"; exit 2; }

# 每一格不透明的地方合起來的範圍：alpha 拿出來當亮度，cropdetect 不重設就是一路累積的最大範圍。
crop=$(ffmpeg -hide_banner -nostats -framerate $FPS -i "$DIR/%03d.png" \
  -vf "alphaextract,cropdetect=limit=0:round=2:reset=0" -f null - 2>&1 \
  | grep -o 'crop=[0-9:]*' | tail -1 | cut -d= -f2)
[ -n "$crop" ] || { echo "$(basename "$DIR"): nothing drawn, skipped"; exit 3; }
IFS=: read -r w h x y <<EOF
$crop
EOF
# 舞台大小：留白不能超出去。
stage=$(ffprobe -v error -select_streams v -show_entries stream=width,height -of csv=p=0 "$DIR/000.png")
sw=${stage%,*}; sh=${stage#*,}
x=$((x - MARGIN)); [ $x -lt 0 ] && x=0
y=$((y - MARGIN)); [ $y -lt 0 ] && y=0
w=$((w + 2 * MARGIN)); [ $((x + w)) -gt "$sw" ] && w=$((sw - x))
h=$((h + 2 * MARGIN)); [ $((y + h)) -gt "$sh" ] && h=$((sh - y))
w=$((w / 2 * 2)); h=$((h / 2 * 2))
ffmpeg -hide_banner -loglevel error -y -framerate $FPS -i "$DIR/%03d.png" \
  -filter_complex "[0]crop=$w:$h:$x:$y:exact=1[fg];color=c=$BG:s=${w}x$h:r=$FPS[bg];[bg][fg]overlay=shortest=1,scale=iw*$SCALE:ih*$SCALE:flags=lanczos,format=yuv420p" \
  -c:v libx264 -crf 18 "$OUT" || { rm -f "$OUT"; exit 1; }
echo "$OUT"
