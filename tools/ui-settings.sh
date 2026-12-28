#!/bin/sh
set -eu
if [ "${1:-}" != --inside-xvfb ]; then
    exec xvfb-run -a -s '-screen 0 1440x960x24' sh "$0" --inside-xvfb "${1:-build/ImageViewer}" "${2:-target/debug/imageviewer}"
fi
binary=$2
rust=$3
. tools/viewer-x11.sh
wait_for wm_ready
settings="$XDG_CONFIG_HOME/imageviewer-rs/settings.json"
album="$work/相册, A&B"
mv "$work/photos" "$album"
mkdir "$work/legacy"
printf '[main_window]\nrecent_folder_paths=%s/legacy\n[viewer_window]\nslideshow_interval_ms=1500\n' "$work" > "$XDG_CONFIG_HOME/gyl30/ImageViewer.conf"
printf '{"dark":true,"folders":[],"preview":{"mode":"Width","looping":true},"sort":{"key":"Name","descending":true},"gallery_window":{"size":[800,550]}}\n' > "$settings"
"$binary" "$album" &
app=$!
wait_for focused ImageViewer
wait_for thumbnails_ready
open_first() {
    sleep 0.35
    xdotool key --delay 140 Home Return
    wait_for focused 'Viewer - color.webp (128x96) [1/5]'
}
close_viewer() {
    xdotool key Escape
    wait_for focused ImageViewer
    sleep 0.3
    xdotool key alt+F4
    wait "$app"
    app=
}
check_settings() {
    python3 - "$settings" "$album" "$1" <<'PY'
import json, sys
from pathlib import Path

settings = json.loads(Path(sys.argv[1]).read_text())
assert settings["dark"] is True, settings
assert settings["folders"] == [sys.argv[2], str(Path(sys.argv[2]).parent / "legacy")], settings
assert settings["preview"] == dict(mode=sys.argv[3], seconds=1.5, looping=True), settings
assert settings["sort"] == dict(key="Name", descending=True), settings
PY
}
open_first
xdotool key ctrl+1
sleep 0.3
close_viewer
check_settings Actual
python3 - "$settings" <<'PY'
import json, sys
from pathlib import Path

assert json.loads(Path(sys.argv[1]).read_text())["gallery_window"]["size"] == [800, 550]
PY
"$rust" &
app=$!
wait_for focused ImageViewer
sleep 0.6
xdotool key alt+1
sleep 0.7
open_first
xdotool key ctrl+0
sleep 0.3
close_viewer
check_settings Fit
"$binary" &
app=$!
wait_for focused ImageViewer
sleep 0.4
xdotool key alt+1
sleep 0.7
open_first
close_viewer
check_settings Fit
echo "Qt 与 $rust 双向恢复最近记录、排序、主题、预览模式和播放设置"
