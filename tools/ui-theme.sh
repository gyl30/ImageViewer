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
# 使用相同窗口尺寸。只比较空白画布和工具栏，弹窗单独检查中心区域。
check_colors() {
    size=$(xdotool getwindowgeometry --shell "$1")
    width=$(echo "$size" | sed -n 's/^WIDTH=//p')
    height=$(echo "$size" | sed -n 's/^HEIGHT=//p')
    import -window "$1" -depth 8 rgb:- | python3 -c '
from collections import Counter
from statistics import median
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

if role in {"shift+slash", "Delete"}:
    if (w,h)==(900,560) and sample(22,455,64,40)==target:
        raise SystemExit("未检测到应用内弹窗遮罩")
    if theme in ("XP", "Mac") and role=="shift+slash":
        # 经典主题表格为白底，Mac 隔行使用浅蓝色。
        if theme=="Mac" and sample(w//2-75, h//2-32, 150, 64)==bytes.fromhex("edf3fc"):
            sys.exit(0)
        target = bytes.fromhex("ffffff")
    check(w//2-75, h//2-32, 150, 64)
else:
    if theme in ("XP","Mac"):
        # 渐变跨行变化，按行采样再取中位数，排除少量文字和图标。
        rows = [sample(300,y,320,1) for y in range(10,30)]
        r,g,b = map(median, zip(*rows))
        if not (b-r > 100 if theme=="XP" else max(r,g,b)-min(r,g,b)<8 and 145 <= r <= 225):
            raise SystemExit(f"{theme} {role} 标题栏不匹配 {(r,g,b)}")
    else:
        check(350, 12, 110, 22)
    check(70, 428, 100, 64)
' "$2" "$3" "$width" "$height"
}

toggle_theme() {
    xdotool windowactivate --sync "$gallery"
    xdotool mousemove --window "$gallery" 240 408 click 3
    sleep 0.25
    xdotool mousemove 1800 960
    xdotool key --delay 160 Up Up Right
    case "$next" in
        Light) ;;
        Dark) xdotool key Down ;;
        XP) xdotool key --delay 120 Down Down ;;
        Mac) xdotool key --delay 120 Down Down Down ;;
    esac
    xdotool key Return
    xdotool mousemove 1800 960
    sleep 0.5
}

for theme in Light Dark XP Mac; do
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
    case "$theme" in
        Light) next=Dark ;;
        Dark) next=XP ;;
        XP) next=Mac ;;
        Mac) next=Light ;;
    esac
    toggle_theme
    check_colors "$gallery" "$next" 图库
    check_colors "$preview" "$next" 预览
    xdotool windowactivate --sync "$preview"
    xdotool key Escape
    wait_for focused ImageViewer
    xdotool key Home
    for key in shift+slash Delete; do
        xdotool key "$key"
        sleep 0.6
        check_colors "$(xdotool getwindowfocus)" "$next" "$key"
        xdotool key Escape
        wait_for focused ImageViewer
        sleep 0.25
    done
    xdotool key alt+F4
    wait "$app"
    app=
done
echo "主题切换、弹窗与重启恢复通过 $binary"
