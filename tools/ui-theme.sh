#!/bin/sh
# 逐窗口采样，避免字体抗锯齿和窗口管理器边框影响对照。
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- build/ImageViewer target/debug/imageviewer target/debug/imageviewer-gpui \
            target/debug/imageviewer-gtk4 target/debug/imageviewer-iced target/debug/imageviewer-slint
    fi
    for binary do
        xvfb-run -a -s '-screen 0 1920x1080x24' sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi

binary=$2
. tools/viewer-x11.sh
wait_for wm_ready
echo 'dark_theme=false' >> "$XDG_CONFIG_HOME/gyl30/ImageViewer.conf"
case "${binary##*/}" in
    imageviewer) toggle=683 ;;
    *) toggle=830 ;;
esac

# 使用相同窗口尺寸。只比较空白画布和工具栏，弹窗单独检查中心区域。
check_colors() {
    size=$(xdotool getwindowgeometry --shell "$1")
    width=$(echo "$size" | sed -n 's/^WIDTH=//p')
    height=$(echo "$size" | sed -n 's/^HEIGHT=//p')
    import -window "$1" -depth 8 rgb:- | python3 -c '
from collections import Counter
from pathlib import Path
import re, sys

theme, role = sys.argv[1:3]
w, h = map(int, sys.argv[3:])
data = sys.stdin.buffer.read()
if len(data) != w*h*3:
    raise SystemExit("窗口截图尺寸不匹配")
palette = Path("app_theme.cc").read_text().split("theme_colors k"+theme+" =", 1)[1]
target = bytes.fromhex(re.search("#([0-9a-fA-F]{6})", palette)[1])

def sample(x, y, width, height):
    offsets = (3*(row*w+col) for row in range(y,y+height) for col in range(x,x+width))
    return Counter(data[i:i+3] for i in offsets).most_common(1)[0][0]

def check(x, y, width, height):
    actual = sample(x, y, width, height)
    if actual != target:
        raise SystemExit(f"{role} ({x},{y}) 预期 {target.hex()}，得到 {actual.hex()}")

if role=="弹窗":
    if (w,h)==(900,560) and sample(22,455,64,40)==target:
        raise SystemExit("未检测到应用内弹窗遮罩")
    check(w//2-75, h//2-32, 150, 64)
else:
    check(350, 12, 110, 22)
    check(70, 428, 100, 64)
' "$2" "$3" "$width" "$height"
}

toggle_theme() {
    xdotool windowactivate --sync "$gallery"
    if [ "${binary##*/}" = ImageViewer ]; then
        # 从图库空白处打开右键菜单，倒数第三项为主题。
        xdotool mousemove --window "$gallery" 240 408 click 3
        xdotool key --delay 120 Up Up Up Right
        if [ "$theme" = Light ]; then xdotool key Down; fi
        xdotool key Return
    else
        xdotool mousemove --window "$gallery" "$toggle" 24
        sleep 0.2
        xdotool click 1
    fi
    xdotool mousemove 1800 960
    sleep 0.5
}

for theme in Light Dark; do
    "$binary" "$work/photos" &
    app=$!
    wait_for focused ImageViewer
    if [ "$theme" = Light ]; then wait_for thumbnails_ready; fi
    gallery=$(xdotool getwindowfocus)
    sleep 0.4
    xdotool windowsize "$gallery" 900 560 windowmove "$gallery" 42 54
    sleep 0.5
    check_colors "$gallery" "$theme" 图库
    xdotool key --delay 140 Home Return
    wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
    preview=$(xdotool getwindowfocus)
    sleep 0.4
    xdotool windowsize "$preview" 900 560 windowmove "$preview" 970 54
    sleep 0.5
    check_colors "$preview" "$theme" 预览
    toggle_theme
    if [ "$theme" = Light ]; then next=Dark; else next=Light; fi
    check_colors "$gallery" "$next" 图库
    check_colors "$preview" "$next" 预览
    xdotool windowactivate --sync "$preview"
    xdotool key Escape
    wait_for focused ImageViewer
    xdotool key Home
    for key in F1 Delete; do
        xdotool key "$key"
        sleep 0.6
        check_colors "$(xdotool getwindowfocus)" "$next" 弹窗
        xdotool key Escape
        wait_for focused ImageViewer
        sleep 0.25
    done
    xdotool key alt+F4
    wait "$app"
    app=
done
echo "主题切换、弹窗与重启恢复通过 $binary"
