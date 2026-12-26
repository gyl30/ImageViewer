#!/bin/sh
set -eu

if [ "$#" -eq 0 ]; then
    echo "用法：$0 软件包.deb [软件包.rpm ...]" >&2
    exit 2
fi

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
for package do
    root="$dir/${package##*/}"
    mkdir -p "$root"
    case "$package" in
        *.deb) dpkg-deb -x "$package" "$root" ;;
        *.rpm) rpm2cpio "$package" | (cd "$root" && cpio -idm --quiet --no-absolute-filenames) ;;
        *) echo "不支持的包格式 $package" >&2; exit 2 ;;
    esac
    test -f "$root/usr/share/icons/hicolor/scalable/apps/imageviewer-rs.svg"
    desktop-file-validate "$root"/usr/share/applications/*.desktop
    for ui in egui gpui iced slint gtk4; do
        binary=imageviewer-$ui
        if [ "$ui" = egui ]; then binary=imageviewer; fi
        desktop="$root/usr/share/applications/io.github.gyl30.ImageViewerRust.$ui.desktop"
        grep -Fxq "Exec=$binary %f" "$desktop"
        "$root/usr/bin/$binary" --version | grep '^ImageViewer '
    done
    echo "通过 $package"
done
