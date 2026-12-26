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
for pass in save restore; do
    "$binary" "$work/photos" &
    app=$!
    wait_for focused ImageViewer
    if [ "$pass" = save ]; then wait_for thumbnails_ready; fi
    sleep 0.5
    check_window gallery 832 574 156 119
    xdotool key --delay 120 Home Return
    wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
    sleep 0.4
    check_window preview 684 456 312 236
    xdotool key Escape
    wait_for focused ImageViewer
    if [ "$pass" = save ]; then
        xdotool key alt+F4
        wait "$app"
        app=
    fi
done

# 仅操作本次 Xvfb 会话复制的样例和临时回收站。
removed() { test ! -e "$work/photos/$1"; }
xdotool key --delay 120 Home
for file in color.bmp color.gif; do
    test -f "$work/photos/$file"
    xdotool key --delay 120 Delete
    case "${binary##*/}" in
        ImageViewer) wait_for focused '移到回收站'; xdotool key --delay 120 Left Return ;;
        imageviewer) sleep 0.4; xdotool key --delay 120 Tab Tab Return ;;
        *) wait_for focused '移到回收站'; xdotool key --delay 120 Return ;;
    esac
    wait_for removed "$file"
    wait_for focused ImageViewer
    sleep 0.3
done
xdotool key Return
wait_for focused 'Viewer - color.jpg (128x96) [1/3]'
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
