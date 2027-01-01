#!/bin/sh
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- build/ImageViewer target/debug/imageviewer-slint
    fi
    for binary do
        sh tools/viewer-xvfb.sh "$0" "$binary"
    done
    exit 0
fi

binary=$(realpath "$2")
. tools/viewer-x11.sh
wait_for wm_ready
"$binary" --help-all | grep -q '用法'
"$binary" --version | grep '^ImageViewer '
"$binary" "$work/photos/color.jpg" &
app=$!
single='Viewer - color.jpg (128x96) [1/1]'
wait_for focused "$single"
xdotool key Escape
wait_for focused ImageViewer
sleep 0.5
xdotool key --delay 80 alt+2
wait_for focused "$single"
xdotool key Escape
wait_for focused ImageViewer
sleep 0.3
xdotool key --delay 80 ctrl+alt+o
sleep 0.6
xdotool key 2
wait_for focused "$single"
echo "最近图片键盘重开通过 $binary"
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=

mkdir "$work/-album"
for n in $(seq -w 1 30); do
    cp "$work/photos/color.bmp" "$work/-album/$n.bmp"
done
(cd "$work" && exec "$binary" -- -album) &
app=$!
wait_for focused ImageViewer
gallery=$(xdotool getwindowfocus)
initial_size() {
    xdotool getwindowgeometry "$gallery" | grep -q 'Geometry: 1024x768'
}
wait_for initial_size
sleep 0.5
xdotool windowsize "$gallery" 440 395 windowmove "$gallery" 40 60
sleep 0.6
xdotool key Home
sleep 0.3
drag() {
    xdotool mousemove --window "$gallery" "$1" "$2" sleep 0.3 mousedown 1 sleep 0.2 \
        mousemove --window "$gallery" "$1" "$3" sleep 0.25 mouseup 1
    sleep 0.5
}
open_tile() {
    xdotool mousemove --window "$gallery" 145 230 click --repeat 2 --delay 120 1
    wait_for focused "Viewer - $1.bmp (128x96) [$2/30]"
    xdotool key Escape
    wait_for focused ImageViewer
    sleep 0.3
}
drag 434 54 360
open_tile 30 30
xdotool key Home
sleep 0.4
drag 9 320 60
open_tile 02 2
echo "图库滚动通过 $binary"

clipboard_is() {
    [ "$(timeout 2 xclip -selection clipboard -out 2>/dev/null)" = "$1" ]
}
xdotool key --delay 120 Home ctrl+c
wait_for clipboard_is "$work/-album/01.bmp"
xdotool key Return
wait_for focused 'Viewer - 01.bmp (128x96) [1/30]'
xdotool key Right
wait_for focused 'Viewer - 02.bmp (128x96) [2/30]'
xdotool keydown ctrl keydown shift key c sleep 0.2 keyup shift keyup ctrl
clipboard_is "$work/-album/01.bmp"
xdotool key --delay 0 ctrl+alt+c ctrl+shift+c
sleep 0.2
clipboard_is "$work/-album/01.bmp"
xdotool key ctrl+c
wait_for clipboard_is "$work/-album/02.bmp"
echo "复制路径通过 $binary"
xdotool key Home
wait_for focused 'Viewer - 01.bmp (128x96) [1/30]'
preview=$(xdotool getwindowfocus)
# 预览盖住图库时跳到末尾，移开后图库应能直接打开最后一张。
xdotool windowsize "$preview" 840 650 windowmove "$preview" 20 30 sleep 0.3 key End
wait_for focused 'Viewer - 30.bmp (128x96) [30/30]'
xdotool windowmove "$preview" 540 30 sleep 0.4
xdotool windowactivate --sync "$gallery" mousemove --window "$gallery" 145 230 click --repeat 2 --delay 120 1
wait_for focused 'Viewer - 30.bmp (128x96) [30/30]'
xdotool key Home
wait_for focused 'Viewer - 01.bmp (128x96) [1/30]'
xdotool windowactivate --sync "$gallery" sleep 0.3 key End Return
wait_for focused 'Viewer - 30.bmp (128x96) [30/30]'
test "$(xdotool getwindowfocus)" = "$preview"
xdotool windowactivate --sync "$gallery" sleep 0.3 key --delay 60 ctrl+alt+o
sleep 0.5
xdotool key 1
sleep 0.7
focused ImageViewer
echo "复用预览与打开目录焦点通过 $binary"
xdotool windowactivate --sync "$preview" key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=

convert -size 1600x1800 gradient:red-blue "$work/grad.bmp"
"$binary" "$work/grad.bmp" &
app=$!
wait_for focused 'Viewer - grad.bmp (1600x1800) [1/1]'
window=$(xdotool getwindowfocus)
xdotool windowsize "$window" 1200 800 windowmove "$window" 30 40
xdotool mousemove --window "$window" 350 233
center_color() {
    import -window "$window" -crop "1x1+${3:-600}+408" -depth 8 rgb:- | python3 -c '
import sys
r, g, b = sys.stdin.buffer.read()
if g != 0 or abs(r + b - 255) > 2 or abs(r - int(sys.argv[1])) > int(sys.argv[2]):
    sys.exit(1)
print(r, g, b)
' "$1" "$2"
}
wait_for center_color 127 2
check_key() {
    xdotool key "$1"
    wait_for center_color "$2" "$3"
}
check_key ctrl+1 127 2
check_key Down 122 2
check_key Up 127 2
check_key Next 50 3
check_key Prior 150 4
check_key ctrl+0 127 2
check_key equal 138 2
check_key ctrl+1 127 2
check_key Next 50 3
xdotool windowsize "$window" 1000 800
wait_for center_color 127 2 500
xdotool key ctrl+r
xdotool mousemove --window "$window" 500 408
sleep 0.5
xdotool click 7
wait_for center_color 144 10 500
xdotool click 6
wait_for center_color 128 2 500
echo "预览滚动、调整窗口和缩放通过 $binary"
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=

mkdir "$work/tall"
convert -size 200x4000 xc:red xc:blue -append "$work/tall/long.bmp"
"$binary" "$work/tall" &
app=$!
wait_for focused ImageViewer
window=$(xdotool getwindowfocus)
xdotool windowsize "$window" 1280 800
wait_for center_color 255 2 110
xdotool key --repeat 12 --delay 70 Next
wait_for center_color 0 2 110
xdotool key Home
wait_for center_color 255 2 110
echo "长图首尾显示通过 $binary"
xdotool key alt+F4
wait "$app"
app=

python3 - "$work/strip.bmp" <<'PY'
import struct,sys
w,h=18000,100
row=bytes((255,0,0))*8930+bytes((0,0,255))*140+bytes((255,0,0))*8930
with open(sys.argv[1],"wb") as f:
    f.write(struct.pack("<2sIHHIIiiHHIIiiII",b'BM',54+w*h*3,0,0,54,40,w,h,1,24,0,w*h*3,0,0,0,0))
    f.write(row*h)
PY
"$binary" "$work/strip.bmp" &
app=$!
wait_for focused 'Viewer - strip.bmp (18000x100) [1/1]'
preview=$(xdotool getwindowfocus)
xdotool windowsize "$preview" 1200 800
sleep 0.6
measure() {
    import -window "$preview" -crop 256x256+472+280 -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
if len(data) != 256*256*3: sys.exit(1)
def red(x,y):
    i = 3*(y*256+x)
    return data[i] > 220 and data[i+2] < 30
w = sum(red(x,128) for x in range(256))
h = sum(red(128,y) for y in range(256))
if abs(w-int(sys.argv[1])) > 1 or abs(h-int(sys.argv[2])) > 1:
    sys.exit(1)
print(w,h)
' "$1" "$2"
}
# 缩放热区覆盖在画布上，适应窗口时仍然各留 2 像素。
canvas_width=1200
check_width() {
    import -window "$preview" -crop 1200x1+0+408 -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
width = sum(g < 20 and r + b >= 245 for r,g,b in zip(data[::3], data[1::3], data[2::3]))
if abs(width - int(sys.argv[1])) > 1:
    sys.exit(1)
print("画面宽度", width)
' "$1"
}
xdotool key ctrl+0
wait_for check_width "$((canvas_width - 4))"
xdotool key ctrl+2
wait_for check_width "$canvas_width"
xdotool key ctrl+1
wait_for measure 140 100
xdotool key ctrl+r
wait_for measure 100 140
echo "全景图原始大小通过 $binary"
