#!/bin/sh
set -eu

if [ "${1:-}" = "--all" ]; then
    for suffix in '' -gpui -iced -slint -gtk4; do
        binary="${2:-target/debug}/imageviewer$suffix"
        echo "检查 $binary"
        sh "$0" "$binary"
    done
    exit 0
fi

if [ "${1:-}" != "--inside-xvfb" ]; then
    exec xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "${1:-target/debug/imageviewer}"
fi

binary=$2
. tools/viewer-x11.sh
cp tools/release/fixtures/corrupt.png "$work/photos/"
# 识别测试 PNG 的橙蓝棋盘，检查实际绘制区域的宽高，空白窗口不能通过。
picture_shape() {
    import -window root -crop 360x360+540+300 -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
xs, ys = [], []
for i in range(0, len(data), 3):
    r, g, b = data[i:i+3]
    if abs(g-96)<10 and ((abs(r-224)<10 and abs(b-64)<10) or (abs(r-64)<10 and abs(b-223)<10)):
        xs.append(i//3%360)
        ys.append(i//3//360)
if not xs:
    sys.exit(1)
w, h = max(xs)-min(xs)+1, max(ys)-min(ys)+1
sys.exit(abs(w-int(sys.argv[1]))>4 or abs(h-int(sys.argv[2]))>4)
' "$1" "$2"
}
case "${binary##*/}" in
    imageviewer-gpui|imageviewer-iced|imageviewer-slint|imageviewer-gtk4)
        launch_viewer
        # 最近菜单等待确认，不能直接加载第一项。
        xdotool key --delay 120 ctrl+alt+o
        sleep 0.4
        if thumbnails_ready; then echo "最近菜单提前打开了目录" >&2; exit 1; fi
        xdotool key Return
        wait_for thumbnails_ready
        # 从画布聚焦“最近”，空格应打开菜单，不能预览选中的首图。
        xdotool key --delay 140 Home Tab Tab space
        sleep 0.3
        focused ImageViewer
        xdotool key --delay 120 Escape
        ;;
    *) start_viewer ;;
esac
xdotool key --delay 100 Home Return
for entry in 'bmp 1' 'gif 2' 'jpg 3' 'png 4' 'webp 5'; do
    if [ "${entry#* }" != 1 ]; then xdotool key Right; fi
    title="Viewer - color.${entry% *} (128x96) [${entry#* }/5]"
    wait_for focused "$title"
    echo "$title"
    if [ "${entry% *}" = png ]; then
        wait_for picture_shape 128 96
        xdotool key ctrl+r
        wait_for picture_shape 96 128
        xdotool key equal
        wait_for picture_shape 115 154
        xdotool key F11
        wait_for fullscreen
        xdotool key Escape
        wait_for windowed
        wait_for focused "$title"
    fi
done
xdotool key Delete
case "${binary##*/}" in
    imageviewer) sleep 0.3 ;; # egui 在预览里绘制确认框
    *) wait_for focused '移到回收站' ;;
esac
xdotool key Escape
test -f "$work/photos/color.webp"
wait_for focused "$title"
xdotool key Escape
wait_for focused ImageViewer
xdotool key --delay 100 ctrl+shift+o
wait_for focused zenity
xdotool key ctrl+l
sleep 0.2
xdotool type --delay 8 "$PWD/tools/release/fixtures/color.jpg"
sleep 0.3
xdotool key Return
wait_for focused 'Viewer - color.jpg (128x96) [1/1]'
xdotool key Escape
wait_for focused ImageViewer
xdotool key --delay 60 alt+F4
wait "$app"
app=
grep -q 'color.jpg' "$XDG_CONFIG_HOME/imageviewer-rs/settings.json"
echo '图库、预览、取消删除、单图打开和设置保存通过'
