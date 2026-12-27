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
embedded=$(convert -size 12x8 xc:red PNG32:- | base64 | tr -d '\n')
cat >"$work/direct.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="120" height="80">
    <rect width="120" height="80" fill="blue"/>
    <image width="120" height="80" xlink:href="data:image/png;base64,$embedded"/>
</svg>
EOF
gzip -c "$work/direct.svg" > "$work/direct.svgz"
cp "$work/direct.svg" "$work/direct.unknown"
red_center() {
    import -window "$preview" -crop 1x1+400+308 -depth 8 rgb:- |
        python3 -c 'import sys
rgb = sys.stdin.buffer.read()
sys.exit(0 if len(rgb) == 3 and rgb[0] > 240 and max(rgb[1:]) < 15 else 1)'
}
for ext in tiff ico pbm pgm ppm tga svg svgz unknown xbm xpm wbmp icns; do
    size=120x80
    path="$work/direct.$ext"
    case $ext in
        svg|svgz|unknown) ;;
        wbmp) convert -size "$size" xc:black "$path" ;;
        icns)
            size=128x128
            convert -size "$size" xc:red PNG32:- | python3 -c '
import struct, sys
png = sys.stdin.buffer.read()
sys.stdout.buffer.write(struct.pack(">4sI4sI", b"icns", 16 + len(png), b"ic07", 8 + len(png)) + png)
' > "$path"
            ;;
        tga)
            convert -size 120x80 xc:red "$path"
            # Qt 识别 Truevision 2.0 文件尾。
            printf '\000\000\000\000\000\000\000\000TRUEVISION-XFILE.\000' >>"$path"
            ;;
        *) convert -size 120x80 xc:red "$path" ;;
    esac
    "$binary" "$path" &
    app=$!
    wait_for focused "Viewer - direct.$ext ($size) [1/1]"
    case $ext in
        svg|svgz|unknown|icns|xpm)
            preview=$(xdotool getwindowfocus)
            xdotool windowsize "$preview" 800 600
            wait_for red_center
            echo "中心像素通过 $ext $binary"
            ;;
    esac
    echo "单图打开通过 $ext $binary"
    xdotool key Escape
    wait_for focused ImageViewer
    # 等待窗口管理器完成从预览到图库的焦点切换。
    xdotool sleep 0.3 key alt+F4
    wait "$app"
    app=
done
