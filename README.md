# ImageViewer

本地瀑布流图片浏览器。CMake 构建 C++ / Qt 版，Cargo 可分别构建五个 Rust 桌面界面。
支持 JPEG、PNG、WebP、GIF、BMP，提供排序、大图预览、缩放、旋转和回收站删除。

| 实现 | 界面 | 在仓库根目录构建 | 可执行文件 |
| --- | --- | --- | --- |
| C++17 | Qt 6 Widgets | `cmake -S . -B build` 后运行 `cmake --build build --target ImageViewer` | `build/ImageViewer` |
| Rust | egui / eframe（默认） | `cargo build --release --locked -p imageviewer-egui` | `target/release/imageviewer` |
| Rust | GPUI | `cargo build --release --locked -p imageviewer-gpui` | `target/release/imageviewer-gpui` |
| Rust | iced | `cargo build --release --locked -p imageviewer-iced` | `target/release/imageviewer-iced` |
| Rust | Slint | `cargo build --release --locked -p imageviewer-slint` | `target/release/imageviewer-slint` |
| Rust | GTK4 | `cargo build --release --locked -p imageviewer-gtk4` | `target/release/imageviewer-gtk4` |

下文的 Linux 安装包和 macOS 打包说明适用于 C++ 版。Rust 版可[直接从源码运行](#rust-版)。

当前版本为内部候选 `0.1.0-rc.1`，尚无正式 Release。**项目许可证未确定，本地验收包不构成再分发授权。**

## Linux 安装

首轮目标为 amd64/x86_64 的 Debian 12、Ubuntu 24.04 和 Fedora 43。
使用发行版共享 Qt 库，不捆绑 Qt 或图片插件。

```sh
# Debian 12 / Ubuntu 24.04
sudo apt install ./imageviewer_0.1.0~rc1-1_amd64.deb

# Fedora 43
sudo dnf install ./imageviewer-0.1.0-0.1.rc1.fc43.x86_64.rpm
```

安装后从应用菜单打开 ImageViewer，或运行 `ImageViewer`。
工具栏只保留“打开”文件夹入口和“最近”列表；图片可通过拖放、双击图库项目，或使用 `Ctrl+Shift+O` 直接打开（不显示单独按钮）。
图库用方向键选择图片，`Enter` 或 `Space` 打开，`Delete` 移到回收站；右键菜单中可以排序。
工具栏问号按钮或 `F1` 打开快捷键表格。预览窗口提供相同的问号入口，并有太阳/月亮主题切换按钮。
预览支持方向键、`Space`/`Backspace` 和鼠标侧键翻图，`Esc` 返回图库；全屏时先退出全屏。
双击在原始大小和适应窗口之间切换；图片完整显示时滚轮翻图，放大后滚轮滚动画面，`Ctrl`+滚轮缩放。
全屏时隐藏工具栏，指针移到屏幕顶端会重新显示；右键可打开常用操作菜单。
C++ 版命令行提供 `--help`、`--version`；尚未提供文件位置参数，因此桌面入口不声明“打开方式”文件关联。

```sh
sudo apt purge imageviewer       # Debian / Ubuntu
sudo dnf remove imageviewer     # Fedora
```

卸载删除系统安装文件，保留个人设置和缓存，不删除图片。

## 从源码构建

### Rust 版

仓库使用 Cargo workspace。安装 rustup 后，在仓库根目录运行以下命令。
`rust-toolchain.toml` 选用 Rust 1.101.0。Linux 上 GPUI 的间接依赖 `oo7` 要求 Rust 至少为 1.95。

```sh
# Debian / Ubuntu 基础依赖和桌面工具
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libgl1-mesa-dev \
    libfontconfig1-dev fonts-noto-cjk zenity libglib2.0-bin xdg-utils

# GPUI 还需要 XKB 的 X11 开发库和可用的图形驱动
sudo apt install libxkbcommon-x11-dev mesa-vulkan-drivers

# GTK4 目标需要 GTK 4.6 或更高版本
sudo apt install libgtk-4-dev

# 默认运行 egui，保留原有命令和可执行文件名
cargo run --locked

# 只运行所选界面，可传入图片或文件夹
cargo run --locked -p imageviewer-gpui -- tools/release/fixtures
cargo run --locked -p imageviewer-iced -- tools/release/fixtures/color.gif
cargo run --locked -p imageviewer-slint
cargo run --locked -p imageviewer-gtk4

# 一次构建全部 Rust 可执行文件
cargo build --workspace --locked
```

每个界面在 `rust/<框架名>/` 中独立声明依赖。单独构建时无需安装其他 UI 框架或 Qt。
五个界面共用 `rust/core/` 中的扫描、排序、解码、瀑布流布局、缩略图缓存和预览变换。
GPUI、iced、Slint 和 GTK4 还共用浏览状态、快捷键、工具栏和菜单定义。它们使用系统窗口装饰，
目前只有 egui 版会记住窗口位置和大小。四个新界面在 CPU 上处理旋转与镜像，
egui 版通过纹理坐标完成这两项变换。

按 `Ctrl+O` 打开文件夹，`Ctrl+Shift+O` 打开单图。用方向键选图后按 `Enter` 打开独立预览。
按 `Ctrl+Alt+O` 展开最近列表，`Alt+1…9` 直接打开对应项目。按 `F1` 查看快捷键。
切换目录或排序时，已打开的预览保留原列表。

五个 Rust 版本的图库工具栏保留打开文件夹、最近、排序和更多。
预览窗口变窄时，右转和播放会移入更多菜单，播放期间暂停按钮保持可见。
显示方式按钮提供适应窗口、原始大小和适应宽度，更多菜单可选择播放间隔和循环播放。
使用 `Tab` 和 `Shift+Tab` 移动焦点，用空格或回车激活按钮。
Rust 版通过 `image` 和 `zune-jpeg` 解码，支持 GIF、WebP 动画、EXIF 方向与拍摄信息。
Linux 上删除前需要确认，随后调用 `gio trash`，失败时保留原图。

五个 Rust 界面共用最近记录、主题和缩略图缓存，与 C++ 版分开。
Linux 上的默认路径是 `~/.config/imageviewer-rs/settings.json` 和
`~/.cache/imageviewer-rs/thumbnails/`，遵循 XDG 目录设置。同时运行多个界面时，最后退出的进程会写入设置。
缩略图按 64 MiB 目标淘汰非可见项，磁盘缓存目标为 128 MiB 和 1000 个文件。
正在显示的纹理和解码临时内存会增加实际用量。

Rust 版对超大图采用更保守的限制。JPEG 可缩小解码，原图按每像素 4 字节估算超过 1 GiB 时拒绝加载。
其他格式的单帧像素预算为 256 MiB。超出预览尺寸限制时，状态栏会标注原始尺寸。

```sh
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked

# Linux 桌面测试使用独立的虚拟显示器、临时配置和图片副本
sudo apt install xvfb xauth x11-utils xdotool i3-wm imagemagick python3
cargo build --workspace --locked
tools/rust-smoke.sh --all
# 也可只测试一个目标
tools/rust-smoke.sh target/debug/imageviewer-gpui
```

桌面测试在 Linux X11 下检查五种图片格式、独立预览、旋转、缩放、全屏、取消删除、单图打开和设置保存。
运行全部测试需要本机的 OpenGL 和 Vulkan 驱动，虚拟机可使用 Mesa 软件渲染。

### 功能模糊测试

[不变量与历史缺陷](docs/invariants.md)列出数学模型、已知反例、回归测试覆盖范围和性能基准的复跑方法。

`cargo test --workspace` 会运行 `rust/core/tests/fuzz/` 下的属性测试。
它们随机生成有效的 JPEG、PNG、BMP、GIF、WebP 图片、图库尺寸和操作序列，
核对原图与缩略图、增量排版、可见区域、键盘选图、缩放、旋转、镜像和拖动边界。
失败时 proptest 会缩减输入并输出可重放的用例。用固定种子可重复同一轮测试。

```sh
PROPTEST_RNG_SEED=371 PROPTEST_CASES=10000 cargo test --locked -p imageviewer-core --test fuzz
```

Linux 桌面测试沿用上面的 Xvfb 环境。脚本在临时目录里打乱五张样例图的顺序，
生成选图、翻图、全屏和返回操作，每一步都核对活动窗口标题和全屏状态。
六个界面还会在“更多”获得焦点后缩窄和放宽窗口，分别用回车和空格打开菜单，检查是否误翻图，以及关闭菜单后能否继续翻图。
省略 `SEED` 时会随机选取并打印种子。用相同的种子和步数可重放操作序列。

```sh
# 默认检查五个 Rust 可执行文件
cargo build --workspace --locked
SEED=371 STEPS=100 tools/ui-fuzz.sh

# 可指定一个或多个已构建的程序，使用相同的操作序列
SEED=371 STEPS=100 tools/ui-fuzz.sh build/ImageViewer target/debug/imageviewer-gpui
```

### C++ 版

工程最低支持 Qt 6.4.2，需要 Core、Gui、Widgets、Concurrent、Svg 模块。
Qt 6.2.4 已实测无法编译现有目录权限接口；未为旧 Qt 添加兼容分支。

```sh
# Debian 12 / Ubuntu 24.04 构建依赖
sudo apt install build-essential cmake ninja-build qt6-base-dev libqt6svg6-dev qt6-image-formats-plugins

cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF
cmake --build build --target ImageViewer --parallel 4
./build/ImageViewer
```

手工安装可在配置时设置 `-DCMAKE_INSTALL_PREFIX=/usr/local`，再执行 `sudo cmake --install build --strip`。
运行回归测试时使用 `-DBUILD_TESTING=ON`，构建 `imageviewer_tests` 后执行 `ctest --test-dir build --output-on-failure`。
排查内存错误和未定义行为时再加 `-DIMAGEVIEWER_SANITIZE=ON`，发现错误的测试会直接失败；CI 也运行这一配置。
测试和 benchmark 不会被安装进正式包。

## macOS CI 构建

GitHub Actions 为 Intel (`x86_64`) 和 Apple Silicon (`arm64`) 分别构建并测试 Qt 应用，生成包含 Qt 运行库的 `.app` ZIP 工件。它们用于 CI 下载验收；当前没有 Developer ID 签名或公证，不作为已签名的正式 macOS 发布包。

## 发布与支持范围

- [Linux 构建、打包、安装验收流程](docs/linux-release.md)
- [0.1.0-rc.1 本地安装包验收与依赖清单](docs/releases/0.1.0-rc.1/validation.md)
- [现有功能和资源验收](docs/final-acceptance-2026-10-25.md)

已完成的真实桌面验收范围是 Linux/Xorg 单屏及静态 100%/150%/200% DPI，基于 Qt 6.9.3。
本轮发行包使用系统 Qt，具体版本与包验收结果以发布报告为准，不将旧性能数字外推为新包保证。
真实跨屏、动态硬件 DPI、原生 Wayland 和其他 Linux 架构/发行版尚未承诺支持。macOS x86_64 与 arm64 目前由 CI 构建、运行测试并检查打包启动，尚未完成真实 Mac 设备验收。
大图解码可能产生明显临时内存峰值，64 MiB 缩略图缓存预算不是整个进程的内存上限。

## 许可证

仓库目前没有确定的项目许可证。维护者确认源码、图标和其他资源许可后，才能对外发布。
安装包中的 `copyright` 仅说明当前状态；Qt 和系统依赖沿用发行版各自的许可证。
