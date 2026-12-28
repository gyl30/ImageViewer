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
mkdir "$work/orientation"
cp tests/fixtures/orientation/* "$work/orientation/"
"$binary" "$work/orientation" &
app=$!
wait_for focused ImageViewer
gallery_ready() {
    [ "$(find "$XDG_CACHE_HOME" -name '*.thumb' | wc -l)" -eq 8 ]
}
wait_for gallery_ready
xdotool key --delay 140 Home Return
corners_match() {
    import -window "$preview" -crop 120x120+340+248 -depth 8 rgb:- | python3 -c '
import sys
data = sys.stdin.buffer.read()
if len(data) != 120*120*3:
    sys.exit(1)
colors = {(1,0,0): "R", (0,1,0): "G", (0,0,1): "B", (1,1,0): "Y"}
samples = []
for y in (45, 75):
    for x in (45, 75):
        start = (y*120+x)*3
        samples.append(colors.get(tuple(c>200 for c in data[start:start+3]), "?"))
sys.exit(0 if "".join(samples) == sys.argv[1] else 1)
' "$1"
}
for entry in 1.png:RGBY 2.webp:GRYB 3.png:YBGR 4.webp:BYRG \
             5prefix.webp:RBGY 6.png:BRYG 7.webp:YGBR 8anim.webp:GYRB; do
    file=${entry%:*}
    index=$(printf '%s' "$file" | cut -c1)
    if [ "$index" -gt 1 ]; then xdotool key Right; fi
    if [ "$index" -lt 5 ]; then size=120x60; else size=60x120; fi
    wait_for focused "Viewer - $file ($size) [$index/8]"
    if [ "$index" -eq 1 ]; then
        preview=$(xdotool getwindowfocus)
        xdotool windowsize "$preview" 800 600
    fi
    wait_for corners_match "${entry#*:}"
    echo "方向和四角颜色通过 $entry $binary"
done
xdotool key Escape
wait_for focused ImageViewer
xdotool sleep 0.3 key alt+F4
wait "$app"
app=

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
for ext in tiff oriented.tiff pdf ico multi.ico cur pbm pgm ppm pnm pam tga svg svgz unknown xbm xpm wbmp icns; do
    size=120x80
    path="$work/direct.$ext"
    case $ext in
        svg|svgz|unknown) ;;
        pdf)
            if [ "${binary##*/}" = ImageViewer ] && [ "${CHECK_QT_PDF:-0}" != 1 ]; then
                continue
            fi
            size=60x120
            cp tests/fixtures/two-pages.pdf "$path"
            ;;
        oriented.tiff)
            size=60x120
            cp tests/fixtures/oriented.tiff "$path"
            ;;
        multi.ico|cur)
            size=16x16
            cp tests/fixtures/first-layer.ico "$path"
            if [ "$ext" = cur ]; then
                printf '\002' | dd of="$path" bs=1 seek=2 conv=notrunc status=none
                printf '\010\000\011\000' | dd of="$path" bs=1 seek=10 conv=notrunc status=none
            fi
            ;;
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
        oriented.tiff|pdf)
            preview=$(xdotool getwindowfocus)
            xdotool windowsize "$preview" 800 600
            wait_for corners_match BRYG
            echo "$ext 方向和四角颜色通过 $binary"
            ;;
        svg|svgz|unknown|icns|xpm|pnm|pam|multi.ico|cur)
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
