#!/bin/sh
set -eu

if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -eq 0 ]; then
        set -- target/debug/imageviewer target/debug/imageviewer-gpui target/debug/imageviewer-gtk4 \
            target/debug/imageviewer-iced target/debug/imageviewer-slint
    fi
    bus=$(mktemp -d /tmp/imageviewer-bus.XXXXXXXX)
    trap 'rm -r "$bus"' EXIT
    cp /usr/share/dbus-1/services/org.a11y.Bus.service "$bus/"
    cat >"$bus/session.conf" <<CONFIG
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=$bus</listen>
  <servicedir>$bus</servicedir>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
CONFIG
    for binary do
        GSETTINGS_BACKEND=memory XDG_RUNTIME_DIR="$bus" xvfb-run -a -s '-screen 0 1440x960x24' \
            dbus-run-session --config-file="$bus/session.conf" -- sh "$0" --inside-xvfb "$binary"
    done
    exit 0
fi

binary=$2
session=$DBUS_SESSION_BUS_ADDRESS
. tools/viewer-x11.sh
export DBUS_SESSION_BUS_ADDRESS="$session" GIO_USE_VFS=local GTK_USE_PORTAL=0 NO_AT_BRIDGE=0
probe() {
    /usr/bin/python3 tools/atspi.py "$@"
}
AT_SPI_BUS_ADDRESS=$(probe init "$session")
export AT_SPI_BUS_ADDRESS
wait_for wm_ready
"$binary" "$work/photos" &
app=$!
wait_for focused ImageViewer
wait_for thumbnails_ready
xdotool key Home
probe gallery
for round in 1 2; do
    xdotool key --delay 150 Home Return
    wait_for focused 'Viewer - color.bmp (128x96) [1/5]'
    probe 下一张
    wait_for focused 'Viewer - color.gif (128x96) [2/5]'
    probe 返回图库
    wait_for focused ImageViewer
    probe gallery
    echo "无障碍导航第 $round 轮通过 $binary"
done
