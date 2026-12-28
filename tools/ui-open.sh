#!/bin/sh
# Qt 和五个 Rust 前端都应从同一个选择窗口浏览目录、预览图片和切换图库。
set -eu
if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- build/ImageViewer target/debug/imageviewer target/debug/imageviewer-gpui target/debug/imageviewer-gtk4 \
            target/debug/imageviewer-iced target/debug/imageviewer-slint
    fi
    for binary do
        xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi
binary=$2
. tools/viewer-x11.sh
mkdir "$work/photos/旅行相册"
cp "$work/photos/color.jpg" "$work/photos/旅行相册/mountain.jpg"
wait_for wm_ready
"$binary" "$work/photos" &
app=$!
wait_for focused ImageViewer
gallery=$(xdotool getwindowfocus)
sleep 0.5
xdotool windowsize "$gallery" 900 580 windowmove "$gallery" 40 40
sleep 0.5

# 从图库空白处的右键菜单打开选择器，双击进入子目录并预览图片。
xdotool mousemove --window "$gallery" 780 510 click 3
sleep 0.3
xdotool mousemove 1380 910
xdotool key --delay 150 Down Return
case "${binary##*/}" in
    ImageViewer|imageviewer-gtk4) wait_for focused '打开图片或文件夹' ;;
esac
sleep 0.6
picker=$(xdotool getwindowfocus)
case "${binary##*/}" in
    ImageViewer) y=128 ;;
    imageviewer-gtk4) y=132 ;; # GTK4 使用独立对话框。
    *) y=201 ;;
esac
xdotool mousemove --window "$picker" 290 "$y" click --repeat 2 --delay 140 1
sleep 0.6
xdotool mousemove --window "$picker" 305 "$y" click --repeat 2 --delay 140 1
wait_for focused 'Viewer - mountain.jpg (128x96) [6/6]'
xdotool key Escape
wait_for focused ImageViewer

# 取消不改变上次打开的位置，旧快捷键也进入统一选择窗口。
xdotool key ctrl+shift+o
sleep 0.5
xdotool key --delay 160 BackSpace Escape
wait_for focused ImageViewer
xdotool key ctrl+o
sleep 0.5
xdotool key BackSpace
sleep 0.4
xdotool key --delay 160 Home Return
sleep 0.6
xdotool key --delay 160 Home Return
wait_for focused 'Viewer - mountain.jpg (128x96) [1/1]'
xdotool key Escape
wait_for focused ImageViewer
echo "$binary 双击浏览、打开图片、取消和打开文件夹通过"
