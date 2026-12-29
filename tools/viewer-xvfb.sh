#!/bin/sh
set -eu

script=$1
shift
args="-screen 0 ${VIEWER_TEST_SCREEN:-1440x960x24}"
for binary do
    case "${binary##*/}" in
        imageviewer-gpui)
            # GPUI 优先选择 32 位透明窗口，Mesa 23.2.1 的 llvmpipe Vulkan 在 Xvfb 下会将它画成纯黑。
            args="$args -extension Composite"
            break
            ;;
    esac
done
set -- sh "$script" --inside-xvfb "$@"
if [ -n "${VIEWER_TEST_BUS:-}" ]; then
    set -- dbus-run-session --config-file="$VIEWER_TEST_BUS" -- "$@"
fi
exec xvfb-run -a -s "$args" "$@"
