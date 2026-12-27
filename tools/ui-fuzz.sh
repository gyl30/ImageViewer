#!/bin/sh
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- target/debug/imageviewer target/debug/imageviewer-gpui target/debug/imageviewer-iced \
               target/debug/imageviewer-slint target/debug/imageviewer-gtk4
    fi
    seed=${SEED:-$(python3 -c 'import secrets; print(secrets.randbits(64))')}
    steps=${STEPS:-64}
    echo "SEED=$seed STEPS=$steps"
    for binary do
        echo "检查 $binary"
        xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "$binary" "$seed" "$steps"
    done
    exit 0
fi

binary=$2
. tools/viewer-x11.sh
python3 - "$3" "$4" "$work/photos" "$work/resize" "$work/modifiers" >"$work/actions" <<'PY'
from pathlib import Path
import random
import sys

rng = random.Random(int(sys.argv[1]))
steps = int(sys.argv[2])
if steps < 1:
    sys.exit("STEPS 需要为正整数")
photos = sorted(Path(sys.argv[3]).glob("color.*"))
rng.shuffle(photos)
names = []
for i, path in enumerate(photos):
    name = f"photo-{i+1}{path.suffix}"
    path.rename(path.with_name(name))
    names.append(name)

# 每步都要求窗口、图片序号或全屏状态改变，避免丢失按键也能通过。
index = None
full = False
for step in range(1, steps + 1):
    if index is None:
        key, index = rng.choice([("Home", 0), ("End", len(names) - 1)])
        key += "+" + rng.choice(["Return", "space"])
    else:
        choices = [("F11", index), ("Escape", index if full else None)]
        if index:
            choices.extend([(k, index - 1) for k in ("Left", "BackSpace", "h")])
            choices.append(("Home", 0))
        if index < len(names) - 1:
            choices.extend([(k, index + 1) for k in ("Right", "space", "l")])
            choices.append(("End", len(names) - 1))
        key, index = rng.choice(choices)
        if key == "F11":
            full = not full
        elif key == "Escape":
            full = False
    title = "ImageViewer" if index is None else f"Viewer - {names[index]} (128x96) [{index + 1}/{len(names)}]"
    print(step, key, "fullscreen" if full else "windowed", title)

# 在导航序列之后取样，保证已有种子的翻图顺序不变。
with Path(sys.argv[4]).open("w") as sizes:
    for width in (rng.randint(440, 526), rng.randint(560, 1180)):
        print(width, rng.randint(320, 700), names[0], names[-1], file=sizes)

with Path(sys.argv[5]).open("w") as modifiers:
    ignored = ["shift+q", "shift+f", "shift+F11", "shift+Delete", "shift+F1", "shift+F5", "alt+F1"]
    rng.shuffle(ignored)
    moves = [
        ("ctrl+Home", 0), ("shift+End", 4), ("ctrl+BackSpace", 3), ("shift+Right", 4),
        ("shift+Left", 3), ("ctrl+Left", 2), ("ctrl+Right", 3),
        ("alt+Right", 4), ("alt+Left", 3),
    ]
    for skip, (key, index) in zip(ignored + ["shift+h", "shift+l"], moves, strict=True):
        print(skip, key, f"Viewer - {names[index]} (128x96) [{index + 1}/{len(names)}]", file=modifiers)
PY
start_viewer

expected() {
    focused "$title" || return 1
    case "$mode" in
        fullscreen) fullscreen ;;
        windowed) windowed ;;
    esac
}

read -r _ _ _ last < "$work/resize"
xdotool key --delay 120 End shift+F1 shift+Home shift+Left Return
wait_for focused "Viewer - $last (128x96) [5/5]"
mode=windowed
while read -r skip key title; do
    echo "修饰键  $skip $key  $title"
    xdotool key --delay 120 "$skip" "$key"
    wait_for expected
done < "$work/modifiers"
xdotool key shift+Escape
wait_for focused ImageViewer

while read -r step key next_mode next_title; do
    mode=$next_mode
    title=$next_title
    printf '%s %s  %s  %s\n' "$step" "$key" "$mode" "$title"
    case "$key" in
        Home+*|End+*) xdotool key --delay 90 "${key%+*}" "${key#*+}" ;;
        *) xdotool key --delay 40 "$key" ;;
    esac
    wait_for expected
done < "$work/actions"
# 退出全屏时焦点可能短暂移到图库。等同一张预览恢复普通窗口，再关闭它。
if [ "$mode" = fullscreen ]; then
    xdotool key Escape
    mode=windowed
    wait_for expected
fi
if [ "$title" != ImageViewer ]; then
    xdotool key Escape
    wait_for focused ImageViewer
fi
resized() {
    xdotool getwindowgeometry "$win" | grep -Fq "Geometry: ${width}x$height"
}

window_count() {
    [ "$(xdotool search --onlyvisible --pid "$app" | wc -l)" -eq "$1" ]
}

# Qt 和 egui 的标题栏还有窗口按钮，倒序聚焦“更多”所需的按键数不同。
focus_more() {
    case "${binary##*/}" in
        ImageViewer)
            # Qt 关闭菜单后保留按钮焦点。
            if [ "$activate" = Return ]; then
                xdotool key --delay 120 shift+Tab shift+Tab shift+Tab shift+Tab
            fi ;;
        imageviewer) xdotool key --delay 120 shift+Tab shift+Tab shift+Tab ;;
        *) xdotool key --delay 120 shift+Tab ;;
    esac
}

xdotool key --delay 120 Home Return
activate=Return
while read -r width height first last; do
    echo "工具栏焦点  ${width}x$height  更多 $activate Escape End"
    wait_for focused "Viewer - $first (128x96) [1/5]"
    focus_more
    win=$(xdotool getwindowfocus)
    xdotool windowsize "$win" "$width" "$height"
    wait_for resized
    # 原生弹窗消失时，i3 会把焦点交给指针下的窗口。让指针留在预览画布内。
    xdotool mousemove --window "$win" "$((width / 2))" "$((height / 2))"
    sleep 0.15
    # 激活按钮不能同时翻图。Escape 只应关闭菜单，End 应能翻到末张。
    xdotool key --delay 150 "$activate"
    wait_for focused "Viewer - $first (128x96) [1/5]"
    case "${binary##*/}" in
        imageviewer-gtk4|ImageViewer)
            wait_for window_count 3
            xdotool key Escape
            wait_for window_count 2
            xdotool key End ;;
        *) xdotool key --delay 150 Escape End ;;
    esac
    wait_for focused "Viewer - $last (128x96) [5/5]"
    if [ "$activate" = Return ]; then xdotool key Home; fi
    activate=space
done < "$work/resize"
xdotool key Escape
wait_for focused ImageViewer
read -r width height first last < "$work/resize"
echo "图库重排  ${width}x$height  重新打开末图"
win=$(xdotool getwindowfocus)
xdotool windowsize "$win" "$width" "$height"
wait_for resized
sleep 0.25
xdotool key Return
wait_for focused "Viewer - $last (128x96) [5/5]"

# 用同一种子生成的窄窗尺寸，覆盖重开时从普通窗口切到全屏的路径。
win=$(xdotool getwindowfocus)
xdotool windowsize "$win" "$width" "$height"
wait_for resized
sleep 0.25
xdotool key F11
wait_for fullscreen
mode=fullscreen
for close in q alt+F4 q alt+F4; do
    if [ "$close" = q ]; then
        select_key=Home
        title="Viewer - $first (128x96) [1/5]"
    else
        select_key=End
        title="Viewer - $last (128x96) [5/5]"
    fi
    echo "全屏重开  ${width}x$height  $close $select_key  $title"
    # 快速松开 Alt，覆盖焦点切换时图库只收到修饰键状态更新的情况。
    xdotool key --delay 1 "$close"
    wait_for focused ImageViewer
    xdotool key --delay 120 "$select_key" Return
    wait_for expected
done
xdotool key Escape
mode=windowed
wait_for expected
win=$(xdotool getwindowfocus)
wait_for resized
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=
echo "通过 $binary"
