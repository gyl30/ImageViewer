#!/bin/sh
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- build/ImageViewer target/debug/imageviewer target/debug/imageviewer-gpui \
               target/debug/imageviewer-iced target/debug/imageviewer-slint target/debug/imageviewer-gtk4
    fi
    if [ "${LARGE_JPEG:-0}" = 1 ]; then
        large_dir=$(mktemp -d)
        trap 'rm -rf "$large_dir"' EXIT
        export IV_LARGE_FILE="$large_dir/large.jpg"
        python3 - <<'PYTHON' | ppmtojpeg > "$IV_LARGE_FILE"
import sys
out = sys.stdout.buffer
out.write(b'P6\n18432 16384\n255\n')
row = bytes((223, 96, 64)) * 18432
for _ in range(16384):
    out.write(row)
PYTHON
    fi
    for binary do
        echo "对照检查 $binary"
        xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi

binary=$2
. tools/viewer-x11.sh
wait_for wm_ready
bounds() {
    xdotool getwindowgeometry --shell "$1" | sed -n '/^\(X\|Y\|WIDTH\|HEIGHT\)=/s/.*=//p'
}
gtk_menu_open() {
    xdotool search --onlyvisible --all --pid "$app" --name '^imageviewer-gtk4$' >/dev/null
}
gtk_menu_closed() { ! gtk_menu_open; }
check_window() {
    role=$1
    win=$(xdotool getwindowfocus)
    if [ "$pass" = save ]; then
        xdotool windowsize "$win" "$2" "$3" windowmove "$win" "$4" "$5"
        sleep 0.4
        bounds "$win" > "$work/$role"
        test "$(tail -2 "$work/$role" | xargs)" = "$2 $3"
    else
        bounds "$win" > "$work/current"
        diff -u "$work/$role" "$work/current"
    fi
}
for pass in save fullscreen restore; do
    "$binary" "$work/photos" &
    app=$!
    wait_for focused ImageViewer
    if [ "$pass" = save ]; then wait_for thumbnails_ready; fi
    sleep 0.5
    check_window gallery 832 574 156 119
    if [ "$pass" = save ]; then
        xdotool key --delay 180 End
        xdotool mousemove --window "$win" 720 455 click 3
        if [ "${binary##*/}" = imageviewer-gtk4 ]; then
            wait_for gtk_menu_open
            xdotool key Escape
            wait_for gtk_menu_closed
            xdotool key Return
        else
            sleep 0.4
            xdotool key --delay 180 Escape Return
        fi
        wait_for focused 'Viewer - color.webp (128x96) [5/5]'
        xdotool key Escape
        wait_for focused ImageViewer
        xdotool mousemove --window "$win" 720 455 click 1
        xdotool key --delay 120 Right Return
        wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
        xdotool key Escape
        wait_for focused ImageViewer
        sleep 0.3
        xdotool mousemove --window "$win" 100 170 click --repeat 2 --delay 100 1
    else
        xdotool key --delay 120 Home Return
    fi
    wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
    if [ "$pass" = fullscreen ]; then
        wait_for fullscreen
        xdotool key Escape
        wait_for windowed
        wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
    fi
    sleep 0.4
    check_window preview 684 456 312 236
    if [ "$pass" = save ]; then
        xdotool key F11
        wait_for fullscreen
        xdotool key q
        wait_for focused ImageViewer
        xdotool key --delay 120 End Return
        wait_for focused 'Viewer - color.webp (128x96) [5/5]'
        wait_for fullscreen
        xdotool key alt+F4
    else
        xdotool key Escape
    fi
    wait_for focused ImageViewer
    if [ "$pass" != restore ]; then
        xdotool key alt+F4
        wait "$app"
        app=
    fi
done

# 仅操作本次 Xvfb 会话复制的样例和临时回收站。
removed() { test ! -e "$work/photos/$1"; }
open_confirmation() {
    xdotool key --delay 120 Delete
    case "${binary##*/}" in
        ImageViewer|imageviewer-gtk4) wait_for focused '移到回收站' ;;
        *) sleep 0.4 ;; # 在当前窗口绘制
    esac
}
xdotool key --delay 120 Home
open_confirmation
xdotool key --delay 120 Return
wait_for focused ImageViewer
sleep 0.3
test -f "$work/photos/color.bmp"
for file in color.bmp color.gif; do
    test -f "$work/photos/$file"
    open_confirmation
    case "${binary##*/}" in
        ImageViewer) xdotool key --delay 120 Left Return ;;
        *) xdotool key --delay 120 Tab Return ;;
    esac
    wait_for removed "$file"
    wait_for focused ImageViewer
    sleep 0.3
done
xdotool key Return
wait_for focused 'Viewer - color.jpg (128x96) [1/3]'
preview=$(xdotool getwindowfocus)
xdotool key F5
open_confirmation
sleep 3.3
test "$(xdotool getwindowname "$preview")" = 'Viewer - color.jpg (128x96) [1/3]'
xdotool key Escape
sleep 0.4
focused 'Viewer - color.jpg (128x96) [1/3]'
wait_for focused 'Viewer - color.png (128x96) [2/3]'
xdotool key F5
xdotool key Home
first='Viewer - color.jpg (128x96) [1/3]'
wait_for focused "$first"
preview=$(xdotool getwindowfocus)
open_confirmation
mv "$work/photos/color.jpg" "$work/moved.jpg"
case "${binary##*/}" in
    ImageViewer) xdotool key --delay 140 Left Return ;;
    *) xdotool key --delay 140 Tab Return ;;
esac
case "${binary##*/}" in
    ImageViewer|imageviewer-gtk4) wait_for focused '移到回收站失败' ;;
    *) sleep 0.6 ;;
esac
xdotool key Right
sleep 0.3
test "$(xdotool getwindowname "$preview")" = "$first"
xdotool key --delay 150 Return
wait_for focused "$first"
xdotool key Right
wait_for focused 'Viewer - color.png (128x96) [2/3]'
test -s "$work/moved.jpg"
xdotool key Escape
wait_for focused ImageViewer
xdotool key alt+F4
wait "$app"
app=
if [ -n "${IV_LARGE_FILE:-}" ]; then
    "$binary" "$IV_LARGE_FILE" &
    app=$!
    wait_for focused 'Viewer - large.jpg (6912x6144) [1/1]'
    echo "大图缩小解码通过 $binary"
fi
echo "通过 $binary"
