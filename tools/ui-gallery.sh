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
"$binary" --help-all | grep -q '用法'
"$binary" --version | grep '^ImageViewer '
mkdir "$work/-album"
for n in $(seq -w 1 30); do
    cp "$work/photos/color.bmp" "$work/-album/$n.bmp"
done
(cd "$work" && exec "$binary" -- -album) &
app=$!
wait_for focused ImageViewer
gallery=$(xdotool getwindowfocus)
initial_size() {
    xdotool getwindowgeometry "$gallery" | grep -q 'Geometry: 1024x768'
}
wait_for initial_size
sleep 0.5
xdotool windowsize "$gallery" 440 395 windowmove "$gallery" 40 60
sleep 0.6
drag() {
    xdotool mousemove --window "$gallery" "$1" "$2" sleep 0.3 mousedown 1 sleep 0.2 \
        mousemove --window "$gallery" "$1" "$3" sleep 0.25 mouseup 1
    sleep 0.5
}
open_tile() {
    xdotool mousemove --window "$gallery" 145 188 click --repeat 2 --delay 120 1
    wait_for focused "Viewer - $1.bmp (128x96) [$2/30]"
    xdotool key Escape
    wait_for focused ImageViewer
    sleep 0.3
}
drag 434 54 350
open_tile 30 30
xdotool key Home
sleep 0.4
drag 9 320 60
open_tile 02 2
echo "图库滚动通过 $binary"
