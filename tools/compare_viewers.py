"""在独立的 X11 显示中对比多个看图程序，输入须为内容不同的静态长 JPEG。"""

import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from hashlib import sha256
from math import ceil
from pathlib import Path

from Xlib import XK, X, display
from Xlib.ext import xtest


def key(screen, name):
    ctrl = screen.keysym_to_keycode(XK.string_to_keysym("Control_L"))
    code = screen.keysym_to_keycode(XK.string_to_keysym(name))
    if name in ("1", "0"):
        xtest.fake_input(screen, X.KeyPress, ctrl)
    xtest.fake_input(screen, X.KeyPress, code)
    xtest.fake_input(screen, X.KeyRelease, code)
    if name in ("1", "0"):
        xtest.fake_input(screen, X.KeyRelease, ctrl)
    screen.flush()


def pixels(screen, width):
    return (
        screen.screen()
        .root.get_image(640 - width // 2, 100, width, 600, X.ZPixmap, 0xFFFFFFFF)
        .data
    )


def measure(screen, name, expected):
    # 小范围高频采样，稳定后再检查大范围像素。稳定等待时间不计入延迟。
    last = pixels(screen, 16)
    start = time.monotonic()
    key(screen, name)
    changed = None
    while time.monotonic() - start < 3:
        frame = pixels(screen, 16)
        now = time.monotonic()
        if frame != last:
            last, changed = frame, now
        elif changed and now - changed > 0.25:
            title = subprocess.check_output(
                ["xdotool", "getwindowfocus", "getwindowname"], text=True
            ).strip()
            if title.startswith(expected):
                image = pixels(screen, 1200)
                # 大图的标题可能先于画面更新，等待像素稳定后再记时。
                if (
                    image != image[:4] * (len(image) // 4)
                    and pixels(screen, 16) == last
                ):
                    return (changed - start) * 1000, sha256(image).hexdigest()
        time.sleep(0.001)
    raise RuntimeError(f"{name} 未显示预期画面 {expected}")


def run(screen, binary, gallery, count, home, frames, args):
    env = dict(
        os.environ,
        HOME=str(home),
        QT_QPA_PLATFORM="xcb",
        DBUS_SESSION_BUS_ADDRESS=f"unix:path={home}/no-bus",
    )
    for kind in ("CACHE", "CONFIG", "DATA"):
        env[f"XDG_{kind}_HOME"] = str(home / kind)
    # Slint 在窗口管理器第一次调整尺寸前就可能请求缩略图，固定初始画布。
    settings = home / "CONFIG" / "imageviewer-rs" / "settings.json"
    settings.parent.mkdir(parents=True, exist_ok=True)
    settings.write_text(
        '{"gallery_window":{"size":[1280,800]},"preview_window":{"size":[1280,800]}}'
    )
    proc = subprocess.Popen([binary, gallery], env=env)
    try:
        time.sleep(1.2)
        if proc.poll() is not None:
            raise RuntimeError(f"{binary} 启动后意外退出")
        # 避免返回图库后光标悬停在卡片上，触发文件提示并改变采样像素。
        xtest.fake_input(screen, X.MotionNotify, x=4, y=4)
        key(screen, "Home")
        time.sleep(args.selection_ms / 1000)
        samples = []
        detail = ("1", "Next", "Prior", "0")
        steps = [("Return", 0)]
        if args.first_switch:
            steps.append(("Right", 1))
        else:
            steps.extend((name, 0) for name in detail)
            steps.extend(("Right", i) for i in range(1, count))
            if args.zoom_after_switch:
                steps.extend((name, count - 1) for name in detail)
        steps.append(("Escape", None))
        for i, (name, index) in enumerate(steps):
            title = "ImageViewer" if index is None else f"Viewer - {index:04}.jpg "
            ms, digest = measure(screen, name, title)
            if frames.setdefault(i, digest) != digest:
                raise RuntimeError(f"{binary} 第 {i + 1} 步画面与首轮不同")
            label = f"Ctrl+{name}" if name in ("1", "0") else name
            if name == "Right" and index == 1:
                label = "FirstRight"
            elif name in detail and index:
                label = f"AfterSwitch.{label}"
            samples.append((label, ms))
        status = Path(f"/proc/{proc.pid}/status").read_text().splitlines()
        peak = next(
            int(line.split()[1]) / 1024 for line in status if line.startswith("VmHWM:")
        )
        subprocess.run(["xdotool", "key", "alt+F4"], check=True)
        if proc.wait(timeout=5) != 0:
            raise RuntimeError(f"{binary} 退出异常")
        return samples, peak
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--selection-ms", type=int, default=700, help="选中到回车的间隔，单位毫秒"
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--first-switch", action="store_true", help="只检查打开、首次切图和返回图库"
    )
    mode.add_argument(
        "--zoom-after-switch", action="store_true", help="最后一张也检查原图和翻页"
    )
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--images", nargs="+", required=True, type=Path)
    parser.add_argument("--viewers", nargs="+", required=True, type=Path)
    args = parser.parse_args()
    if args.rounds < 1 or args.selection_ms < 0 or len(args.images) < 2:
        parser.error("至少需要两张可翻页的长图和一轮测试")
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        gallery = root / "gallery"
        gallery.mkdir()
        for i, path in enumerate(args.images):
            shutil.copyfile(path, gallery / f"{i:04}.jpg")
        config = root / "i3"
        config.write_text(
            "# i3 config file (v4)\nfont pango:Sans 10\n"
            'for_window [class=".*"] border pixel 0, floating enable, resize set 1280 800, move position 0 0\n'
            "bindsym Mod1+F4 kill\n"
        )
        screen = display.Display()
        frames = defaultdict(dict)
        results = defaultdict(list)
        wm = subprocess.Popen(["i3", "-c", config], stdout=subprocess.DEVNULL)
        try:
            time.sleep(0.4)
            for n in range(args.rounds):
                order = args.viewers if n % 2 == 0 else reversed(args.viewers)
                for binary in order:
                    with tempfile.TemporaryDirectory(dir=root) as home:
                        samples, peak = run(
                            screen,
                            binary.resolve(),
                            gallery,
                            len(args.images),
                            Path(home),
                            frames[binary.name],
                            args,
                        )
                    print(
                        binary,
                        n + 1,
                        " ".join(f"{k}={v:.2f}" for k, v in samples),
                        f"MiB={peak:.1f}",
                        flush=True,
                    )
                    for label, value in samples + [("MiB", peak)]:
                        results[binary, label].append(value)
        finally:
            wm.terminate()
            wm.wait()
            screen.close()
        for (binary, label), values in results.items():
            p95 = sorted(values)[ceil(0.95 * len(values)) - 1]
            print(
                binary,
                label,
                len(values),
                f"p50={statistics.median(values):.2f} p95={p95:.2f} min={min(values):.2f} max={max(values):.2f}",
            )


if __name__ == "__main__":
    if os.environ.pop("IV_COMPARE_XVFB", None) != "1":
        os.environ.pop("WAYLAND_DISPLAY", None)
        os.environ.update(
            IV_COMPARE_XVFB="1", XDG_SESSION_TYPE="x11", LIBGL_ALWAYS_SOFTWARE="1"
        )
        os.execvp(
            "xvfb-run",
            [
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1280x800x24",
                sys.executable,
                *sys.argv,
            ],
        )
    main()
