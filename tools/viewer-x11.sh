# shellcheck shell=sh
# 由 Xvfb 内的测试入口加载，binary 指向待测程序。
: "${binary:?}"
app=
work=$(mktemp -d)
export HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache" XDG_DATA_HOME="$work/data"
export QT_QPA_PLATFORM=xcb LIBGL_ALWAYS_SOFTWARE=1 DBUS_SESSION_BUS_ADDRESS="unix:path=$work/no-bus"
unset WAYLAND_DISPLAY
mkdir -p "$HOME" "$XDG_CONFIG_HOME/imageviewer-rs" "$XDG_DATA_HOME" "$work/photos"
cp tools/release/fixtures/color.* "$work/photos/"
printf '{"folders":["%s/photos"],"dark":false}\n' "$work" > "$XDG_CONFIG_HOME/imageviewer-rs/settings.json"
mkdir -p "$XDG_CONFIG_HOME/gyl30"
printf '[main_window]\nrecent_folder_paths=%s/photos\n' "$work" > "$XDG_CONFIG_HOME/gyl30/ImageViewer.conf"
cat > "$work/i3" <<'CONFIG'
# i3 config file (v4)
font pango:Sans 10
for_window [class=".*"] floating enable
bindsym Mod1+F4 kill
CONFIG
i3 -c "$work/i3" > "$work/wm.log" 2>&1 &
wm=$!
cleanup() {
    if [ -n "${app:-}" ]; then
        kill "$app" 2>/dev/null || true
        wait "$app" 2>/dev/null || true
    fi
    kill "$wm" 2>/dev/null || true
    wait "$wm" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT
wait_for() {
    for _ in $(seq 1 160); do
        if [ -n "${app:-}" ] && ! kill -0 "$app" 2>/dev/null; then
            echo "程序提前退出" >&2
            exit 1
        fi
        if "$@"; then return; fi
        sleep 0.1
    done
    echo "等待超时 $*" >&2
    xdotool search --onlyvisible --name . getwindowname %@ >&2 || true
    cat "$work/wm.log" >&2
    exit 1
}
wm_ready() {
    xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id'
}
focused() {
    [ "$(xdotool getwindowfocus getwindowname 2>/dev/null || true)" = "$1" ]
}
thumbnails_ready() {
    [ "$(find "$XDG_CACHE_HOME" -name '*.thumb' 2>/dev/null | wc -l)" -eq "${1:-5}" ]
}
fullscreen() {
    xprop -id "$(xdotool getwindowfocus)" _NET_WM_STATE | grep -q _NET_WM_STATE_FULLSCREEN
}
windowed() {
    state=$(xprop -id "$(xdotool getwindowfocus)" _NET_WM_STATE) || return 1
    case "$state" in *FULLSCREEN*) return 1 ;; esac
}
launch_viewer() {
    wait_for wm_ready
    "$binary" &
    app=$!
    wait_for focused ImageViewer
    # X11 设置焦点早于部分框架完成首帧和输入初始化。
    sleep 0.3
}
start_viewer() {
    launch_viewer
    case "${binary##*/}" in
        ImageViewer) xdotool key --delay 120 ctrl+alt+o 1 ;;
        *) xdotool key --delay 60 alt+1 ;;
    esac
    wait_for thumbnails_ready
}
