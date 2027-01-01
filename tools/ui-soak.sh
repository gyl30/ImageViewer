#!/bin/sh
# 在同一进程反复预览，回到相同的图库位置后比较内存和句柄。
set -eu
if [ "${1:-}" != --inside-xvfb ]; then
    if [ "$#" -lt 4 ] || ! [ "$1" -gt 0 ] 2>/dev/null; then
        echo "用法 $0 秒数 程序 图片1 图片2 [更多图片...]" >&2
        exit 2
    fi
    # 部分 xvfb-run 会合并标准输出和错误流，单独传递采样表的输出。
    exec sh tools/viewer-xvfb.sh "$0" "$@" 3>&1 >&2
fi
exec >&3 3>&-

seconds=$2
binary=$3
shift 3
. tools/viewer-x11.sh
mkdir "$work/album"
count=0
for path do
    count=$((count + 1))
    cp -- "$path" "$work/album/$(printf '%06d' "$count").${path##*.}"
done

position() {
    case "$(xdotool getwindowfocus getwindowname 2>/dev/null || true)" in
        "Viewer - $(printf '%06d' "$1")."*" [$1/$count]") return 0 ;;
    esac
    return 1
}
sample() {
    elapsed=$(($(cut -d. -f1 /proc/uptime) - start))
    awk -v t="$elapsed" -v n="$round" -v phase="$1" -v files="$(find "/proc/$app/fd" -type l | wc -l)" '
        /^(VmRSS|VmHWM|RssAnon|Threads):/ { m[$1]=$2 }
        END { print t, n, phase, m["VmRSS:"], m["RssAnon:"], m["VmHWM:"], m["Threads:"], files }
    ' "/proc/$app/status"
}

wait_for wm_ready
"$binary" "$work/album" >&2 &
app=$!
wait_for focused ImageViewer
gallery=$(xdotool getwindowfocus)
xdotool windowsize "$gallery" 1280 800 windowmove "$gallery" 0 0
sleep 1
start=$(cut -d. -f1 /proc/uptime)
elapsed=0
round=0
echo "seconds round phase rss_KiB anon_KiB peak_KiB threads fds"
while [ "$elapsed" -lt "$seconds" ]; do
    round=$((round + 1))
    xdotool key --delay 180 Home Return
    wait_for position 1
    preview=$(xdotool getwindowfocus)
    xdotool windowsize "$preview" 1280 800 windowmove "$preview" 0 0
    sleep 0.4
    xdotool mousemove --window "$preview" 610 370 key --delay 300 ctrl+1 Next Prior
    xdotool keydown Control_L click 4 click 5 keyup Control_L
    xdotool key --delay 250 ctrl+0 ctrl+r ctrl+l
    wait_for position 1
    sample detail

    # 交替短距离快翻和逐张浏览。每轮检查翻页结果和回看位置。
    limit=$((2 + round * 7 % (count - 1)))
    if [ $((round % 3)) -eq 0 ]; then
        delay=85
    else
        delay=350
        if [ "$limit" -gt 8 ]; then limit=8; fi
    fi
    xdotool key --repeat "$((limit - 1))" --repeat-delay "$delay" Right
    wait_for position "$limit"
    xdotool key BackSpace
    wait_for position "$((limit - 1))"
    xdotool key End
    wait_for position "$count"
    xdotool key F11
    wait_for fullscreen
    sleep 1
    xdotool key Escape
    wait_for windowed
    wait_for position "$count"
    sample last
    xdotool key Escape
    wait_for focused ImageViewer
    xdotool mousemove --window "$gallery" 450 320 click --repeat 4 --delay 100 4
    xdotool key --delay 250 Home Down Home
    sleep 2
    wait_for focused ImageViewer
    sample gallery
    if [ $((round % 24)) -eq 0 ] && [ $((seconds - elapsed)) -ge 65 ]; then
        sleep 65
        wait_for focused ImageViewer
        sample idle
    fi
done

xdotool key alt+F4
wait "$app"
app=
