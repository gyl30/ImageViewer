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
    binary="$root/usr/bin/imageviewer-slint"
    desktop="$root/usr/share/applications/io.github.gyl30.ImageViewerRust.slint.desktop"
    test "$(find "$root/usr/bin" -mindepth 1 -maxdepth 1)" = "$binary"
    test "$(find "$root/usr/share/applications" -name '*.desktop')" = "$desktop"
    desktop-file-validate "$desktop"
    grep -Fxq 'Exec=imageviewer-slint %f' "$desktop"
    grep -Fxq 'TryExec=imageviewer-slint' "$desktop"
    sh "$(dirname "$0")/verify-elf.sh" "$binary"
    "$binary" --version | grep '^ImageViewer '
    echo "通过 $package"
done
