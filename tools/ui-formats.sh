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

binary=$(realpath "$2")
. tools/viewer-x11.sh
wait_for wm_ready
for ext in tiff ico pbm pgm ppm tga svg xbm xpm; do
    path="$work/direct.$ext"
    case $ext in
        svg) printf '%s\n' '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="120" height="80" fill="red"/></svg>' >"$path" ;;
        tga)
            convert -size 120x80 xc:red "$path"
            # Qt 识别 Truevision 2.0 文件尾。
            printf '\000\000\000\000\000\000\000\000TRUEVISION-XFILE.\000' >>"$path"
            ;;
        *) convert -size 120x80 xc:red "$path" ;;
    esac
    "$binary" "$path" &
    app=$!
    wait_for focused "Viewer - direct.$ext (120x80) [1/1]"
    echo "单图打开通过 $ext $binary"
    xdotool key Escape
    wait_for focused ImageViewer
    xdotool key alt+F4
    wait "$app"
    app=
done
