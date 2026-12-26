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
python3 - "$3" "$4" "$work/photos" >"$work/actions" <<'PY'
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
PY
start_viewer

expected() {
    focused "$title" || return 1
    case "$mode" in
        fullscreen) fullscreen ;;
        windowed) windowed ;;
    esac
}
while read -r step key mode title; do
    printf '%s %s  %s  %s\n' "$step" "$key" "$mode" "$title"
    case "$key" in
        Home+*|End+*) xdotool key --delay 90 "${key%+*}" "${key#*+}" ;;
        *) xdotool key --delay 40 "$key" ;;
    esac
    wait_for expected
done < "$work/actions"
if fullscreen; then
    xdotool key Escape
    wait_for windowed
fi
if ! focused ImageViewer; then
    xdotool key Escape
    wait_for focused ImageViewer
fi
xdotool key alt+F4
wait "$app"
app=
echo "通过 $binary"
