#!/bin/sh
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- target/debug/imageviewer-iced target/debug/imageviewer-gpui
    fi
    for binary do
        xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi

binary=$2
export PYTHONPATH="$(python3 -c 'import pathlib, Xlib; print(pathlib.Path(Xlib.__file__).parent.parent)')"
. tools/viewer-x11.sh
mkdir "$work/album"
convert -size 600x1200 xc:red "$work/album/a.bmp"
convert -size 600x1200 xc:blue "$work/album/b.bmp"
wait_for wm_ready
"$binary" "$work/album" &
app=$!
wait_for focused ImageViewer
sleep 1
xdotool key --delay 180 Home Return
wait_for focused 'Viewer - a.bmp (600x1200) [1/2]'
python3 - "${binary##*/}" <<'PY'
import sys
import time

from Xlib import X, XK, display
from Xlib.ext import xtest

screen = display.Display()
window = screen.get_input_focus().focus
geometry = window.get_geometry()
x, y = geometry.width // 2, geometry.height // 2
red, blue = bytes.fromhex("0000ff"), bytes.fromhex("ff0000")


def wait_pixel(target):
    deadline = time.monotonic() + 8
    unexpected = set()
    while time.monotonic() < deadline:
        pixel = window.get_image(x, y, 1, 1, X.ZPixmap, 0xffffffff).data[:3]
        if pixel == target:
            return unexpected
        if pixel not in (red, blue):
            unexpected.add(pixel.hex())
        time.sleep(.001)
    sys.exit(f"等待目标像素超时，目标 {target.hex()}，实际 {pixel.hex()}")


def turn(key, target):
    code = screen.keysym_to_keycode(XK.string_to_keysym(key))
    for event in (X.KeyPress, X.KeyRelease):
        xtest.fake_input(screen, event, code)
    screen.flush()
    return wait_pixel(target)


wait_pixel(red)
steps = [("Right", blue), ("Left", red)]
for key, target in steps:
    turn(key, target)
    time.sleep(.25)

flashes = 0
for key, target in steps * 10:
    if turn(key, target):
        flashes += 1
    time.sleep(.08)
print(f"{sys.argv[1]} 翻图 20 次，出现其他颜色 {flashes} 次")
sys.exit(int(flashes > 0))
PY
