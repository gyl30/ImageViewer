#!/bin/sh
set -eu

script=$1
shift
args="-screen 0 ${VIEWER_TEST_SCREEN:-1440x960x24}"
set -- sh "$script" --inside-xvfb "$@"
if [ -n "${VIEWER_TEST_BUS:-}" ]; then
    set -- dbus-run-session --config-file="$VIEWER_TEST_BUS" -- "$@"
fi
exec xvfb-run -a -s "$args" "$@"
