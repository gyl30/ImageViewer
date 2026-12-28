#!/bin/sh
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- build/ImageViewer target/debug/imageviewer target/debug/imageviewer-gpui \
            target/debug/imageviewer-gtk4 target/debug/imageviewer-iced target/debug/imageviewer-slint
    fi
    for binary do
        xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi

binary=$2
. tools/viewer-x11.sh
echo "检查布局 $binary"
c++ -std=c++17 tools/x11_cursor.cc -lXfixes -lX11 -o "$work/cursor"
check_cursor() {
    actual=$("$work/cursor")
    if [ "$actual" != "$1" ]; then
        echo "指针状态不符，期望 $1，实际 $actual" >&2
        exit 1
    fi
}
start_viewer
gallery=$(xdotool getwindowfocus)
resize() {
    xdotool windowsize "$1" "$2" "${3:-320}" windowmove "$1" 40 60
    xdotool mousemove 1310 850
    sleep 0.5
}
check_preview() {
    wait_for focused "Viewer - color.$1 (128x96) [$2/5]"
    xdotool key Escape
    wait_for focused ImageViewer
    sleep 0.3
}
open_at_y() {
    sleep 0.3
    xdotool mousemove --window "$gallery" 150 "$1" click --repeat 2 --delay 120 1
}
modified_wheel() {
    xdotool keydown "$1" sleep 0.1 click "$2" sleep 0.1 keyup "$1"
}
xdotool key --delay 150 Home Return
wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
xdotool mousemove --window "$(xdotool getwindowfocus)" 610 370
for modifier in Shift_L Alt_L; do
    modified_wheel "$modifier" 5
    sleep 0.3
    wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
done
xdotool click 5
wait_for focused 'Viewer - color.gif (128x96) [2/5]'
sleep 0.2
xdotool click 4
check_preview bmp 1

resize "$gallery" 430 385
xdotool key --delay 150 Home Page_Down Down Return
check_preview gif 2
resize "$gallery" 430 386
xdotool key --delay 150 Home Page_Down Down Return
check_preview jpg 3

resize "$gallery" 430 590
xdotool key --delay 150 g Page_Down Right Return
check_preview jpg 3
xdotool key --delay 150 g Page_Down Page_Up Right Return
check_preview bmp 1
xdotool key --delay 150 g shift+Page_Down
open_at_y 106
check_preview bmp 1
xdotool key --delay 150 g j j j j j j
open_at_y 229
check_preview gif 2
xdotool key --delay 150 g j j j j j j k k
open_at_y 229
check_preview bmp 1
xdotool key --delay 150 Home Down Down
open_at_y 500
check_preview jpg 3
xdotool key --delay 150 Home Return
wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
xdotool key --delay 150 Right Right
check_preview jpg 3
open_at_y 500
check_preview png 4

for width in 430 449 450; do
    resize "$gallery" "$width" 310
    xdotool key --delay 150 Home Right Return
    if [ "$width" = 450 ]; then
        wait_for focused 'Viewer - color.gif (128x96) [2/5]'
    else
        wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
    fi
    xdotool key Escape
    wait_for focused ImageViewer
done

xdotool key --delay 150 Home Return
wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
preview=$(xdotool getwindowfocus)
resize "$preview" 440
capture_zoom() {
    import -window "$1" -crop 46x24+394+292 -depth 8 rgb:- >"$work/$2.rgb"
}
capture_zoom "$preview" short
xdotool key shift+slash
sleep 0.5
# 440×320 的预览窗口位于 (40,60)。向内拖动右下角后，再越过父窗口向外拖。
# 从根窗口取样，同时覆盖 Qt 独立弹窗和 Rust 的内嵌面板。
capture_edge() {
    import -window root -crop 26x24+450+210 -depth 8 rgb:- >"$work/$1.rgb"
}
drag_corner() {
    xdotool mousemove "$1" "$2" sleep 0.1 mousedown 1 sleep 0.1 mousemove "$3" "$4" sleep 0.2 mouseup 1
    sleep 0.4
}
capture_edge initial
drag_corner 465 365 401 309
capture_edge smaller
if cmp -s "$work/initial.rgb" "$work/smaller.rgb"; then echo '快捷键页未随拖动缩小'; exit 1; fi
drag_corner 401 309 720 540
capture_edge restored
cmp "$work/initial.rgb" "$work/restored.rgb"
case "${binary##*/}" in
    ImageViewer) wait_for focused '快捷键' ;;
    *)
        capture_help() {
            import -window "$preview" -crop 360x126+40+99 -depth 8 rgb:- >"$work/$1.rgb"
        }
        capture_help start
        xdotool key End
        sleep 0.5
        capture_help end
        if cmp -s "$work/start.rgb" "$work/end.rgb"; then echo 'End 未滚动到帮助末尾'; exit 1; fi
        xdotool key Home
        sleep 0.5
        capture_help home
        cmp "$work/start.rgb" "$work/home.rgb" ;;
esac
xdotool key Escape
wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
sleep 0.3
xdotool key F11 mousemove 720 650
wait_for fullscreen
sleep 0.6

check_bars() {
    import -window "$preview" -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
assert len(data)==1440*960*3
shown = int(sys.argv[1])
def pixel(x,y):
    i = 3*(y*1440+x)
    return data[i:i+3]
bg = pixel(640, 240)
for y in [range(6,42), range(934,958)]:
    ink = sum(pixel(x,row) != bg for row in y for x in range(12,310))
    assert (ink > 40)==bool(shown), (y,ink,shown)
ys = [y for y in range(390,570) if pixel(720,y) != bg]
assert ys and len(ys)==96 and ys[0] == 432+8*shown, (ys[:1],len(ys),shown)
' "$1"
}
check_bars 0
check_cursor visible
sleep 1.8
check_cursor hidden
xdotool mousemove 718 2
sleep 0.6
check_bars 1
check_cursor visible
sleep 1.8
check_cursor visible
xdotool mousemove 718 64
sleep 0.35
check_bars 1
xdotool mousemove 300 220
sleep 0.6
check_bars 0
check_cursor visible
sleep 1.8
check_cursor hidden
xdotool key Escape
wait_for windowed
sleep 0.3
check_cursor visible
# 只用键盘重进全屏，验证指针恢复不依赖下一次鼠标移动。
xdotool key F11
wait_for fullscreen
sleep 2.5
check_cursor hidden
xdotool key Escape
wait_for windowed
sleep 0.3
check_cursor visible
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=

mkdir "$work/tiles"
for i in 1 2 4 5; do
    cp "$work/photos/color.bmp" "$work/tiles/$i.bmp"
done
convert "$work/photos/color.bmp" -duplicate 1 -append "$work/tiles/3.bmp"
"$binary" "$work/tiles" &
app=$!
wait_for focused ImageViewer
gallery=$(xdotool getwindowfocus)
resize "$gallery" 430 590
xdotool key --delay 150 Home Return
wait_for focused 'Viewer - 1.bmp (128x96) [1/5]'
xdotool key --delay 150 Right Right
wait_for focused 'Viewer - 3.bmp (128x192) [3/5]'
xdotool key Delete
sleep 0.6
case "${binary##*/}" in
    ImageViewer) xdotool key --delay 150 Left Return ;;
    *) xdotool key --delay 150 Tab Return ;;
esac
wait_for focused 'Viewer - 4.bmp (128x96) [3/4]'
xdotool key Escape
wait_for focused ImageViewer
open_at_y 420
wait_for focused 'Viewer - 4.bmp (128x96) [3/4]'
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=

mkdir "$work/long"
for rev in 1 2; do
    name=$(python3 -c 'import sys; print("a_"*50+"Rev_"+sys.argv[1]+"_b"*50+"最终版.png")' "$rev")
    cp tools/release/fixtures/color.png "$work/long/$name"
done
"$binary" "$work/long" &
app=$!
wait_for focused ImageViewer
sleep 0.6
resize "$(xdotool getwindowfocus)" 440
for key in Home End; do
    xdotool key --delay 200 "$key" Delete
    sleep 0.6
    dialog=$(xdotool getwindowfocus)
    case "${binary##*/}" in
        ImageViewer|imageviewer-gtk4)
            wait_for focused '移到回收站'
            import -window "$dialog" -depth 8 rgb:- >"$work/$key" ;;
        *)
            import -window "$dialog" -crop 396x116+22+102 -depth 8 rgb:- >"$work/$key" ;;
    esac
    xdotool key Escape
    wait_for focused ImageViewer
    sleep 0.3
done
if cmp -s "$work/Home" "$work/End"; then echo '无法区分待删除的两个文件名'; exit 1; fi
xdotool key Return
wait_for focused "Viewer - $name (128x96) [2/2]"
preview=$(xdotool getwindowfocus)
resize "$preview" 440
capture_zoom "$preview" long
cmp "$work/short.rgb" "$work/long.rgb"
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"

printf '{"dark":false,"preview":{"looping":true,"seconds":1}}\n' > "$XDG_CONFIG_HOME/imageviewer-rs/settings.json"
printf '[viewer_window]\nslideshow_interval_ms=1000\nslideshow_loop_enabled=true\n' > "$XDG_CONFIG_HOME/gyl30/ImageViewer.conf"
"$binary" "$work/photos/color.bmp" &
app=$!
wait_for focused 'Viewer - color.bmp (128x96) [1/1]'
preview=$(xdotool getwindowfocus)
xdotool mousemove 1320 910
image_matches() {
    focused 'Viewer - color.bmp (128x96) [1/1]' || return 1
    import -window "$preview" -crop 240x240+480+280 -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
assert len(data) == 240*240*3
def ink(x, y):
    i = 3*(240*y+x)
    return data[i:i+3] != data[:3]
w = sum(ink(x, 120) for x in range(240))
h = sum(ink(120, y) for y in range(240))
if abs(w-int(sys.argv[2])) > 1 or abs(h-int(sys.argv[3])) > 1:
    sys.exit(1)
print(f"{sys.argv[1]} {w}x{h}")
' "$@"
}
check_image() {
    sleep 0.4
    wait_for image_matches "$@"
}
capture_status() {
    import -window "$preview" -crop 355x23+10+772 -depth 8 rgb:- > "$work/$1.rgb"
}
status_changed() {
    capture_status first && ! cmp -s "$work/normal.rgb" "$work/first.rgb"
}
status_restored() {
    capture_status restored && cmp -s "$work/normal.rgb" "$work/restored.rgb"
}
check_image 初始 128 96
capture_status normal
xdotool key Left
wait_for status_changed
sleep 2
wait_for status_restored
xdotool key --delay 120 ctrl+shift+r ctrl+equal
sleep 0.4
image_matches 忽略无效组合键 128 96
xdotool key --delay 120 ctrl+r ctrl+shift+equal
check_image 旋转放大 115 154
xdotool key F5
sleep 1.2
check_image 单图循环 115 154
xdotool key --delay 120 F5 Home
check_image Home 128 96
xdotool key ctrl+l
check_image 左转 96 128
xdotool key End
check_image End 128 96
xdotool mousemove --window "$preview" 610 370
modified_wheel Control_L 4
check_image 滚轮放大 154 115
modified_wheel Control_L 5
check_image 滚轮缩小 128 96
xdotool key --delay 0 equal equal
check_image 连续放大 184 138
xdotool key ctrl+0
check_image 复位 128 96
xdotool keydown Control_L sleep 0.1 click --repeat 2 --delay 0 4 sleep 0.1 keyup Control_L
check_image 连续滚轮放大 184 138
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=

convert -size 1600x1200 xc:blue -fill lime -draw 'rectangle 0,0 1599,575' \
    -fill red -draw 'rectangle 0,0 494,332' "$work/bands.bmp"
"$binary" "$work/bands.bmp" &
app=$!
wait_for focused 'Viewer - bands.bmp (1600x1200) [1/1]'
preview=$(xdotool getwindowfocus)
xdotool windowsize "$preview" 1200 800
xdotool mousemove --window "$preview" 350 233
wait_for focused 'Viewer - bands.bmp (1600x1200) [1/1]'
bands_match() {
    import -window "$preview" -crop 1x176+350+233 -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
assert len(data) == 176*3
if data[:3] != bytes.fromhex("ff0000") or data[-3:] != bytes.fromhex(sys.argv[1]):
    sys.exit(1)
' "$1"
}
check_bands() {
    wait_for bands_match "$2"
    echo "$1通过"
}
check_bands 适应窗口 0000ff
modified_wheel Control_L 4
check_bands 滚轮定位 00ff00
xdotool key --delay 100 ctrl+0
check_bands 恢复适应窗口 0000ff
xdotool click --repeat 2 --delay 130 1
check_bands 双击定位 00ff00
echo "布局通过 $binary"
