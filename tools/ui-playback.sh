#!/bin/sh
set -eu
if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- build/ImageViewer target/debug/imageviewer target/debug/imageviewer-gpui \
            target/debug/imageviewer-iced target/debug/imageviewer-slint target/debug/imageviewer-gtk4
    fi
    for binary do
        xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi
binary=$2
. tools/viewer-x11.sh
wait_for wm_ready
"$binary" "$work/photos" &
app=$!
wait_for focused ImageViewer
wait_for thumbnails_ready
gallery=$(xdotool getwindowfocus)
xdotool windowsize "$gallery" 900 570 windowmove "$gallery" 24 64
sleep 0.4
xdotool key --delay 150 Home Return
first='Viewer - color.bmp (128x96) [1/5]'
wait_for focused "$first"
preview=$(xdotool getwindowfocus)
sleep 0.4
xdotool key F5
sleep 0.5
xdotool mousemove --window "$preview" 170 180 click 3
sleep 3.3
test "$(xdotool getwindowname "$preview")" = "$first"
xdotool key Escape
sleep 2
focused "$first"
wait_for focused 'Viewer - color.gif (128x96) [2/5]'
echo "$binary 预览菜单暂停播放，关闭后重新计时"

xdotool key --delay 160 F5 Home
wait_for focused "$first"
xdotool key F5
xdotool windowactivate --sync "$gallery"
sleep 0.3
xdotool mousemove --window "$gallery" 110 107 click 3
advanced() {
    [ "$(xdotool getwindowname "$preview")" = 'Viewer - color.gif (128x96) [2/5]' ]
}
wait_for advanced
xdotool mousemove --window "$gallery" 145 154
sleep 0.2
xdotool click 1
copied_original() {
    [ "$(timeout 2 xclip -selection clipboard -out 2>/dev/null)" = "$work/photos/color.bmp" ]
}
wait_for copied_original
echo "$binary 自动翻图后图库菜单仍复制展开时的路径"

# 从预览菜单设置毫秒精度的间隔，退出后核对实际保存值。
xdotool windowactivate --sync "$preview"
xdotool mousemove 1380 932
xdotool key --delay 140 shift+F10 Down Down Down Down Down Right Up Up Return
sleep 0.4
xdotool key --delay 120 1 period 1 2 5 Return
sleep 0.4
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=
python3 - "$XDG_CONFIG_HOME/imageviewer-rs/settings.json" <<'PY'
import json, sys
with open(sys.argv[1]) as stream:
    seconds = json.load(stream)["preview"]["seconds"]
assert seconds == 1.125, seconds
PY
echo "$binary 自定义播放间隔已保存"
