#!/bin/sh
set -eu

script=$1
shift
# 首次 xprop 探测可能早于 i3 连接。探测退出时保持显示服务，避免 i3 撞上 Xvfb 重置。
args="-noreset -screen 0 ${VIEWER_TEST_SCREEN:-1440x960x24}"
set -- sh "$script" --inside-xvfb "$@"
if [ -n "${VIEWER_TEST_BUS:-}" ]; then
    set -- dbus-run-session --config-file="$VIEWER_TEST_BUS" -- "$@"
fi
exec xvfb-run -a -s "$args" "$@"
