# ImageViewer

本地瀑布流图片浏览器。CMake 构建 C++ / Qt 版，Cargo 构建 Rust / Slint 版。
支持 JPEG、PNG、WebP、GIF、BMP，提供排序、大图预览、缩放、旋转和回收站删除。

| 实现 | 界面 | 在仓库根目录构建 | 可执行文件 |
| --- | --- | --- | --- |
| C++17 | Qt 6 Widgets | `cmake -S . -B build` 后运行 `cmake --build build --target ImageViewer` | `build/ImageViewer` |
| Rust | Slint | `cargo build --release --locked` | `target/release/imageviewer-slint` |

下方 Linux 安装说明适用于 C++ 版。Rust 版可[直接从源码运行](#rust-版)，也可[构建候选包](#rust-候选包)。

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
右击缩略图可预览、复制路径、定位文件或移到回收站。右击图库空白处或标题栏可打开文件夹或图片、查看最近记录、排序、切换主题或清空缓存。也可以直接拖放文件夹或图片，按 `Ctrl+Alt+O` 查看最近记录。
右击图库空白处或标题栏，选择「打开」或按 `Ctrl+O`，即可在同一窗口选择图片或文件夹。`Ctrl+Shift+O` 也会打开这个窗口。
选中条目后按 `Enter` 打开，未选中时打开当前文件夹。双击文件夹或按 `→` 进入下一级，按 `Backspace` 返回。双击图片直接预览。Qt 版还可以按 `Ctrl+L` 输入完整路径。
Qt 版支持浅色、深色、Windows XP 和 Mac OS X 10.6。两个窗口都可以按 `Shift+F10` 打开窗口菜单。Qt 和 Rust 共享明暗偏好，分别记住各自选用的亮色主题。
图库用方向键选择图片，双击、`Enter` 或 `Space` 打开，`Delete` 移到回收站。选中图片后，标题栏会显示复制路径按钮。右击图片可选择「定位文件」。
按 `Ctrl+C` 复制图库选中图片或当前预览图片的路径。按 `?`（通常为 `Shift+/`）查看快捷键。
预览工具栏可直接缩放、选择适应窗口 / 1:1 / 适应宽度、左右旋转、播放幻灯片、切换全屏、复制路径和定位文件。点击播放按钮旁的秒数可选择播放间隔、自定义 0.1 至 60 秒或设置循环播放。窗口变窄时，收起的操作仍可通过右键菜单和快捷键使用。预览右键菜单按“缩放”“旋转与翻转”和“播放设置”归类。
预览支持方向键、`Space`/`Backspace` 和鼠标侧键翻图，`Esc` 返回图库；全屏时先退出全屏。
全屏时按 `Q` 或直接关闭预览窗口，下次打开图片仍为全屏，正常退出并重启应用后也会保留。按 `Esc` 退出全屏可恢复原来的窗口位置和大小。
双击在原始大小和适应窗口之间切换。图片完整显示时滚轮翻图，反向滚动可立即回看上一张。放大后滚轮滚动画面，`Ctrl`+滚轮围绕指针缩放。
全屏时隐藏工具栏和状态栏，指针移到屏幕顶端会同时显示两栏。指针在画布上静止两秒后隐藏，移动鼠标即可恢复。右键可打开常用操作菜单。
Qt 和 Slint 都支持 `--help`、`--help-all`、`--version`，也可以传入一个图片或文件夹路径。路径以短横线开头时，在路径前加 `--`，例如 `ImageViewer -- -album`。Linux 桌面入口支持用“打开方式”打开图片。

```sh
sudo apt purge imageviewer       # Debian / Ubuntu
sudo dnf remove imageviewer     # Fedora
```

卸载删除系统安装文件，保留个人设置和缓存，不删除图片。

## 从源码构建

### Rust 版

仓库使用 Cargo workspace。安装 rustup 后，在仓库根目录运行以下命令。
`rust-toolchain.toml` 选用 Rust 1.101.0。构建 Rust 版无需安装 Qt。

```sh
# Debian / Ubuntu 基础依赖和桌面工具
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libfontconfig1-dev fonts-noto-cjk xdg-utils

# 启动 Slint，也可直接打开文件夹或图片
cargo run --locked
cargo run --locked -- tools/release/fixtures
cargo run --locked -- tools/release/fixtures/color.gif
```

`rust/slint/` 使用 winit 窗口后端和 Slint 软件渲染器。
`rust/core/` 负责扫描、排序、解码、瀑布流布局、缩略图缓存和预览变换。
图库和预览分别记住窗口大小与最大化状态，并在系统支持时恢复位置。

在图库空白处或标题栏右键选「打开」或按 `Ctrl+O`，即可在同一个窗口选择图片或文件夹。原有的 `Ctrl+Shift+O` 也会打开这个窗口。
单击选中条目后，点「打开」或按 `Enter`。图片会在独立窗口预览，文件夹会载入图库。未选择条目时可直接打开当前文件夹。
双击文件夹或按 `→` 进入下级目录，按 `Backspace` 返回上一级。双击图片直接预览。按 `Esc` 取消，浏览过的目录不会写入最近记录。
按 `Ctrl+Alt+O` 展开最近列表，再按 `1…9` 打开对应项目。图库中也可以直接按 `Alt+1…9`。
最近列表先显示文件夹，再显示图片，跳过已失效的路径。按 `Ctrl+C` 复制图库选中图片或当前预览图片的路径，按 `?`（通常为 `Shift+/`）查看快捷键。
切换目录或排序时，已打开的预览保留原列表。再次从图库选图会将原预览窗口带到前台。若排序时目录已被移走，图库保留原列表和选中项。
右击缩略图可预览、复制路径、定位文件或移到回收站。菜单始终操作右击时的图片，即使幻灯片已切到下一张。

图库选中图片后，标题栏显示复制路径按钮。右击图库空白处、标题栏或按 `Shift+F10`，可打开文件夹或图片、查看最近记录、排序、切换主题或清空缓存。
拖动图库滚动条或缩略图之间的空白处可以浏览长列表。扫描时状态栏显示进度，扫描完成后显示文件夹和图片数量。重新选中图片会更新文件大小。
预览放大后，用 `↑` 和 `↓` 小幅滚动，用 `Page Up` 和 `Page Down` 滚动一屏。横向滚轮可以左右平移图片。
在原始大小、适应窗口或适应宽度模式下，调整窗口尺寸会重新居中。手动缩放后调整窗口会尽量保留平移位置。
Qt 和 Slint 都跟随系统夜间模式。系统进入夜间模式时，图库和预览同步切换到深色。退出夜间模式时恢复之前的浅色、Windows XP 或 Mac OS X 10.6。关闭应用后再启动也会检查系统明暗变化。

在图库或预览的右键菜单中选择**主题**可以手动切换。只要系统明暗模式没有改变，重启后也会保留手动选择。
欢迎页、打开窗口、快捷键和删除确认框都使用当前应用主题。预览状态栏右侧显示当前缩放百分比。
预览工具栏可缩放、切换显示方式、左右旋转、播放幻灯片、切换全屏、复制路径和定位文件。窄窗口保留导航和播放按钮，收起的操作仍能通过右键菜单使用。
点击播放按钮旁的秒数，或在预览右键菜单中选择**播放设置**。可选择预设间隔、自定义 0.1 至 60 秒或启用循环播放。
打开预览菜单、删除确认或快捷键对话框时，幻灯片暂停翻图，关闭后重新计时。
使用 `Tab` 和 `Shift+Tab` 移动焦点，用空格或回车激活按钮。
图库扫描 JPEG、PNG、WebP、GIF 和 BMP。预览支持 GIF 和 WebP 动画。图库和预览按 JPEG、PNG、WebP 的 EXIF 方向显示图片，预览状态栏展示拍摄时间和相机型号。
单图选择器还支持 TIFF（含方向）、ICO、CUR、TGA、PBM、PGM、PPM、PNM、PAM、SVG、SVGZ、XBM、XPM、WBMP（类型 0）和 ICNS（不含 JPEG 2000 图层）。
Rust 版使用 Hayro 将 PDF 首页作为单图打开，保留页面旋转和透明背景。PDF 源文件上限为 16 MiB，渲染后每边最多 65535 像素，像素数据最多 256 MiB。Qt 版可选格式随已安装的图像插件而定。
SVG、XBM 和 XPM 源文件上限为 16 MiB，SVGZ 压缩前后均受此限制。SVG 可显示内嵌的 PNG、JPEG、GIF 和 WebP 位图，不读取外部文件或网络图片。
删除确认框默认聚焦“取消”。按回车或 Esc 可取消，按 Tab 选中“移到回收站”后再按回车执行。
确认后，Rust 通过 `trash2` 将文件移到系统回收站，失败时保留原图。删除选中图片后会选中下一张，删除末图则选中上一张。

Qt 和 Slint 共用最近记录、上次打开的目录、明暗偏好、排序、预览模式、播放间隔和循环设置。Qt 保留原生窗口几何信息，Rust 的窗口信息单独保存在 JSON 中。
首次启动新版 Qt 时会合并两边仍然有效的最近记录，每类最多保留 10 条。已有共享设置优先，缺少的项沿用原 Qt 设置。正常退出 Qt 后即可在 Rust 中使用。旧配置中 100 毫秒至 60 秒的非整秒间隔也会保留。
Qt 和 Slint 共用缩略图目录。源文件路径、大小、修改时间和目标尺寸一致时可以复用缓存。旧版 Qt 的独立缓存目录不会自动删除。
Linux 上的默认路径是 `~/.config/imageviewer-rs/settings.json` 和
`~/.cache/imageviewer-rs/thumbnails/`，遵循 XDG 目录设置。同时运行多个实例时，最后退出的进程会写入设置。
Rust 缩略图按 64 MiB 目标淘汰非可见项。Qt 的缩略图内存缓存通常保留 8 MiB，单张较大的缩略图可扩展至 64 MiB。缩小窗口时，Qt 可以直接复用同一版本、覆盖所需区域且宽度不超过目标 1.5 倍的较大缩略图。磁盘缓存目标为 128 MiB 和 1000 个文件。
Qt 在后台并行查询缩略图。待写像素预算用满后，图库继续显示图片，最多保留 64 个待重试的缓存键。重试时已从内存淘汰的图片会跳过写入。清空缓存会同时撤销这些重试。
Qt 还会在同一缓存目录的 `image-sizes.bin` 中保存图片尺寸，重新打开图库时无需逐张读取。大型图库的少量改动暂存到 `image-sizes.bin.delta`，超过 1024 条再合并。已保存的记录远多于当前图库的图片时，不载入也不更新尺寸缓存，尺寸只在本次运行中复用。
Rust 图库先加载可见图片。小幅滚动时预取最近的一张缩略图，整页翻动时预取下一页最多两张新图，预取像素合计最多 16 MiB。改变方向或跳转后，后台会取消不再需要的解码任务。
等待原图时，Qt 可先显示图库中版本匹配的缩略图。Rust 在“适应窗口”模式下也会显示这张缩略图。
Slint 翻页时会短暂保留上一帧，直到目标图或匹配的缩略图就绪。若加载超过 200 毫秒，窗口会撤下上一帧并显示加载提示。

Rust 版缓存多张静态预览图时最多保留 32 MiB。单张图片超过此上限时可单独保留，最大 64 MiB，以便复用刚完成的预取。解码工作预算取 256 MiB 和可用内存八分之一中的较小值，静态预览缓存也受该预算限制。每两秒最多检查一次可用内存，无法读取时按 256 MiB 计算工作预算。
C++ 版的目录扫描、图库和预览共享按文件版本记录的图片信息。图库与预览同时读取同一版本、同一解码尺寸的完整 JPEG、PNG 或 BMP 时，可以共享 Qt 解码结果。预览读图期间，图库会扣除预览预计使用的像素内存再决定是否增加并发，至少允许一张缩略图继续处理。
C++ 版保留 192 MiB 的预览工作预算。完整尺寸的预览缓存上限为 64 MiB，缩小解码的缓存上限为 32 MiB。停留在一张图片约一分钟后，完整尺寸的缓存会缩减到 16 MiB 以内。预览窗口最小化约两秒后，缓存中最多保留刚翻过的一张预览图，限 8 MiB，便于恢复窗口后回看。
打开图库第一张或最后一张图片时，程序可预取唯一相邻的静态图。打开中间的图片时，程序会等到首次相邻翻图后再沿该方向预取一张。Rust 单次预取最多使用当前工作预算的四分之一。关闭预览或从图库选择“清空缓存”会释放预览缓存。
在 Rust 界面中翻到正在预取的图片时，若文件版本未变，预览会复用预取结果。继续翻图时，旧任务可在读取文件、逐行解码非交错静态 PNG、分块解码 JPEG 或切换动画帧时响应取消。
预览按路径、文件大小和修改时间判断文件是否变化。如果覆盖文件时保留了大小和修改时间，请关闭预览再打开。
当前画面、渲染资源和解码临时内存会增加实际用量。
在使用 glibc 的 Linux 上，Slint 版使用 jemalloc。连续翻图时可复用刚释放的内存，停顿后由一个后台线程将空闲页归还给系统。其他平台使用默认分配器。

Rust 为非交错静态 PNG 生成缩略图和限宽预览时，可以逐行解码并缩小，避免在内存中保留整张原图。
图片需要先校正方向、逐行处理占用更多内存或坐标超出精确采样范围时，仍按整帧处理。查看原始大小时仍需保存完整的显示像素。
逐行解码沿用原有的单帧大小限制。

Qt 图库按可见区域读取部分 JPEG 长图。分段边界按原图宽度和 JPEG 宏块对齐，连续缺失的行合并读取。滚动时根据方向、速度和上次加载耗时调整预读，跨屏跳转会取消过期请求。分段缓存只用于图库。
普通缩略图按 36 MiB 的估算预算调度并发解码，计入预览解码、渐进式解码会话、缩略图缓存和待写图片。缓存和待写图片通常共享像素，按两者中较大的占用估算。仍允许单个任务超出预算，也允许一张超大图与小图并行。进程还要为窗口和显示像素分配内存。

检测到支持跳行和 ICC 的 libjpeg-turbo 时，Qt 会为至少 629 万像素、文件不超过 16 MiB 且无需方向校正的长 JPEG 尝试按行解码。目标高度至少 2400 像素、卡片至少三屏高时才请求分段。顺序编码图按分段大小检查像素预算，可以从上一段继续读取。

Rust 对宽度不超过 2048 像素、高度至少 8192 像素的部分顺序编码 JPEG 也能按行预览。支持无重启标记或每排宏块重启一次的 4:4:4 和 4:2:0 图片。适应窗口时先解码八分之一尺寸的底图，放大时按需读取原始行。文件超过 16 MiB 或扫描布局不支持时使用常规解码器。

对于宽度不超过 2048 像素、最多七次扫描且无需系数细化的部分渐进式 JPEG，解码器同步推进各次扫描，只保留输出附近的系数行。首次跳到深处仍需处理前面的压缩数据，此时可先显示低频预览，随后替换为清晰图像。临时预览不写入缓存。其他渐进式 JPEG 沿用分段或 Qt 解码。可用 `-DIMAGEVIEWER_JPEG_BANDS=OFF` 关闭按行解码，Qt 仍可裁剪部分顺序编码长图。

在预览窗口放大这类渐进式 JPEG 长图时，Qt 和 Slint 会保留缩小的底图，优先解码可见区域和相邻部分。返回“适应窗口”时可直接复用底图。跳到较远的位置时，可能会先看到放大的底图，等细节加载后再变清晰。

Qt 按图块缓存细节，向下滚动时可以接着上次的扫描位置读取。Slint 在“适应窗口”模式下先按原图宽高的八分之一解码，标题和缩放比例仍按原图尺寸计算。放大支持的 4:4:4 和 4:2:0 长图时，Slint 按原图行号读取细节。对于 4:2:0 图像，解码器保留相邻两排宏块，用相邻行的色度样本还原分段边界的颜色。其他采样方式和不支持的扫描布局仍使用常规解码器。

Qt 和 Slint 支持 JPEG 缩小解码。原图按每像素 4 字节估算超过 1 GiB 时，仅在解码器确认无需缓存整图系数时加载。
这项限制会拦截超大渐进式 JPEG 和部分多扫描 JPEG。缩小解码的输出和其他格式的单帧像素预算均为 256 MiB。
缩小解码时，状态栏会标注原始尺寸。对于解码后仍超过单张纹理边长限制的全景图，Rust 保留解码尺寸，按可见区域裁剪并上传纹理。裁剪边界尽量对齐到 128 像素的网格，让小幅平移复用同一张纹理。

```sh
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked

# Linux 桌面测试使用独立的虚拟显示器、临时配置和图片副本
sudo apt install xvfb xauth x11-utils xdotool xclip i3-wm imagemagick python3 g++ libxfixes-dev
cargo build --workspace --locked
tools/rust-smoke.sh
```

桌面测试在 Linux X11 下检查五种图片格式、独立预览、旋转、缩放、全屏、取消删除、单图打开和设置保存。

构建 `build/ImageViewer` 和 `target/debug/imageviewer-slint` 后，在仓库根目录运行 `tools/ui-parity.sh`。
脚本检查重启前后两个窗口的位置和尺寸，验证全屏时按 `Q`、关闭窗口或重启应用后能否保留全屏，以及按 `Esc` 能否恢复普通窗口。脚本还会对临时副本连续执行两次回收站删除，检查回车打开的图片。脚本还会在确认期间移走目标文件，检查失败提示是否阻止误翻图。
安装 `netpbm` 后可运行 `LARGE_JPEG=1 tools/ui-parity.sh`，额外核对 18432×16384 JPEG 的预览尺寸。
安装 `python3-xlib` 后，可运行 `tools/ui-switch.sh` 检查 Slint 在两张已缓存的图片间翻页时是否闪现背景色。脚本也接受可执行文件路径。
运行 `tools/ui-playback.sh` 可验证预览菜单暂停计时和图库菜单操作目标。运行 `tools/ui-settings.sh` 可验证 Qt 与 Slint 双向迁移设置。
运行 `tools/ui-formats.sh` 可对照单图格式、扩展名错误的 SVG、多图层 ICO、CUR 及带方向标记的 TIFF。脚本还会用八张 PNG 和 WebP 样图核对 EXIF 方向及四角颜色。需要 Qt 的图像格式和 SVG 插件。安装 Qt PDF 图像插件后，可设置 `CHECK_QT_PDF=1` 同时检查 Qt 的 PDF 首页。
运行 `tools/ui-gallery.sh` 可检查以短横线开头的路径、最近图片快捷键、预览窗口复用、图库拖动、横向滚动、窗口调整和指针缩放。脚本还会测量 18000×100 全景图旋转前后的色块尺寸。
运行 `tools/ui-open.sh` 可在 Qt 和 Slint 验证统一打开入口、双击浏览、取消和切换图库。
运行 `tools/ui-theme.sh` 可在隔离的 X11 桌面上通过右键菜单切换四套主题，对照 Qt 调色板采样标题栏、图库、预览和弹窗，并检查重启恢复。
运行 `tools/ui-layout.sh` 可对照图库分页、`J` 和 `K` 的滚动步长，以及预览切图或删除临时副本后返回图库的定位。脚本还检查窄窗选图、快捷键表滚动、全屏工具栏、指针隐藏与恢复、长文件名和缩放比例。
运行 `tools/ui-accessibility.sh` 可用隔离的 D-Bus 会话检查 Slint 的读屏按钮名称、翻页与关闭后重开预览。需要安装 `python3-dbus`、`at-spi2-core` 和 `dbus-daemon`。
这些脚本都可以传入已构建的程序路径。

### Rust 候选包

Cargo 编译程序，CMake 3.20 及以上版本的 CPack 负责打包。`imageviewer-rs` 可与 Qt 包共存。
Linux、Windows 和 macOS 均打包同一个 Slint 应用。

```sh
# Linux
sudo apt install cmake dpkg-dev rpm rpm2cpio cpio desktop-file-utils
cargo build --release --workspace --locked

cmake -S packaging/rust -B target/package
cpack --config target/package/CPackConfig.cmake -C Release -B dist/rust

# Linux 上解包检查桌面入口、图标和每个程序的版本输出
tools/release/verify-rust.sh dist/rust/*.deb dist/rust/*.rpm
```

自定义 Cargo 输出目录时，在 CMake 配置命令中加上 `-DRUST_BIN_DIR=/path/to/release`。
Windows 使用 WiX 生成 MSI，macOS 生成包含一个 Slint 应用的 ZIP。
手动运行 [Rust 构建与测试](.github/workflows/rust.yml) 可在三个系统上分别生成并检查候选包。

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
脚本还会混合发送带 Shift 和 Ctrl 的按键，检查误翻图、误关窗口和误开弹窗。
在随机生成的窄窗尺寸下，脚本还会用 `Q` 和 `Alt+F4` 连续关闭全屏预览，检查每次重开后的全屏状态和按 `Esc` 后的窗口尺寸。
窗口缩窄和放宽后，各界面用 `Shift+F10` 打开右键菜单，检查是否误翻图以及关闭菜单后能否继续翻图。
省略 `SEED` 时会随机选取并打印种子。用相同的种子和步数可重放操作序列。

```sh
# 默认检查 Slint
cargo build --workspace --locked
SEED=371 STEPS=100 tools/ui-fuzz.sh

# 可指定一个或多个已构建的程序，使用相同的操作序列
SEED=371 STEPS=100 tools/ui-fuzz.sh build/ImageViewer target/debug/imageviewer-slint
```

### C++ 版

工程最低支持 Qt 6.4.2，需要 Core、Gui、Widgets、Concurrent、Svg 模块和 zlib 开发文件。Fedora 使用 `zlib-devel`。Windows CI 使用 `vcpkg install zlib:x64-windows-static-md`，配置 CMake 时通过 `ZLIB_ROOT` 指定安装目录。
Qt 6.2.4 已实测无法编译现有目录权限接口；未为旧 Qt 添加兼容分支。

Linux 构建时，若 `pkg-config` 检测到 libdeflate 1.10 或更高版本，程序会加速部分 16 位 PNG 缩略图的解码。支持逐行缩小的任务按压缩文件、行缓冲和缩略图的大小预约内存。遇到不支持的 PNG 数据块时，会重新申请整图解码预算并交给 Qt 读取。Debian 和 Ubuntu 可安装 `pkg-config` 和 `libdeflate-dev`。未安装依赖或配置时指定 `-DIMAGEVIEWER_USE_LIBDEFLATE=OFF`，程序会沿用 Qt 解码。

```sh
# Debian 12 / Ubuntu 24.04 构建依赖
sudo apt install build-essential cmake ninja-build zlib1g-dev qt6-base-dev libqt6svg6-dev qt6-image-formats-plugins

cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF
cmake --build build --target ImageViewer --parallel 4
./build/ImageViewer
```

C++ 的 Release、RelWithDebInfo 和 MinSizeRel 构建默认启用[编译和链接加固](cmake/Hardening.cmake)。Linux 上优先使用 GCC 的 `-fhardened`，旧版 GCC 和 Clang 分别配置栈保护、标准库检查和链接选项。macOS 和 Windows 使用各自工具链的保护选项。Debug 和 `-DIMAGEVIEWER_SANITIZE=ON` 构建沿用原有配置。需要对照测试时可在独立构建目录中指定 `-DIMAGEVIEWER_HARDENING=OFF`，工具链自身的默认保护仍然生效。

Linux 发布验收对 Qt 和 Slint 的可执行文件检查 PIE、完整 RELRO 和不可执行栈，并拒绝同时可写和可执行的加载段。安装 `binutils` 后，可运行 `tools/release/verify-elf.sh build/ImageViewer` 或 `tools/release/verify-elf.sh target/release/imageviewer-slint`。这项检查只验证 ELF 标记，无法确认所有源文件的编译选项。

配置时加上 `-DIMAGEVIEWER_USE_LIBJPEG=ON`，可在独立预览窗口分块显示大幅 JPEG，减少放大查看时的等待和内存占用。该选项默认关闭，需要 libjpeg-turbo 开发文件，Debian 和 Ubuntu 可安装 `libjpeg-dev`：

```sh
cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF -DIMAGEVIEWER_USE_LIBJPEG=ON
```

一般图片的分块预览适用于约 1678 万至 6710 万像素、文件不超过 64 MiB 的顺序编码 JPEG。对于宽度不超过 2048 像素、高度至少 8192 像素、超过 1678 万像素的顺序编码 JPEG，启用 `IMAGEVIEWER_JPEG_BANDS` 且有可用的 libjpeg-turbo 时也能分块预览。这类长图沿用 64 MiB 的文件限制，整图超过 6710 万像素也可按原始尺寸查看局部。快速向上拖动时画面可能短暂模糊，跳到较远位置也需要等待重新解码。

手工安装可在配置时设置 `-DCMAKE_INSTALL_PREFIX=/usr/local`，再执行 `sudo cmake --install build --strip`。
运行回归测试时使用 `-DBUILD_TESTING=ON`，构建 `imageviewer_tests` 后执行 `ctest --test-dir build --output-on-failure`。
Linux 下还可以构建 `imageviewer_benchmark`。其 `latency.stages` 分列排队、磁盘查询、图片头探测、像素读取、后处理、写入提交和视口绘制耗时。`submit_to_paint` 计到绘制开始，`stages.submit_to_painted` 计到 Qt 视口绘制返回，两者都不含显示器刷新等待。
`stages.submit_to_preview` 单独记录实际绘制的低频预览。预览不计入最终绘制耗时样本和完整覆盖率。
`latency.viewport_coverage` 记录可见图片区域中已有像素的面积比例，空视口记为 -1。`stages.scroll_to_content` 和 `stages.scroll_to_full` 分别统计最近一次滚动到可见区域有图片和完全覆盖的时间。连续滚动会更新起点，`stages.incomplete_viewport` 另计连续缺图的时长。
排查内存错误和未定义行为时再加 `-DIMAGEVIEWER_SANITIZE=ON`，发现错误的测试会直接失败；CI 也运行这一配置。
测试和 benchmark 不会被安装进正式包。

### Linux 下长时间浏览

使用 Xvfb、i3 和 xdotool 在独立桌面运行。传入持续秒数、程序路径和至少两张图库支持的图片。脚本按参数顺序复制到临时目录，使用独立的设置和缓存。

```sh
tools/ui-soak.sh 3600 build/ImageViewer album/*.jpg
tools/ui-soak.sh 3600 target/release/imageviewer-slint album/*.jpg
```

同一进程反复执行缩放、翻页、旋转、全屏和返回图库。脚本核对窗口、文件名和序号，记录常驻内存、匿名常驻内存、进程峰值、线程数和文件描述符数。每 24 轮在剩余时间充足时额外空闲 65 秒。比较相同阶段的多轮样本，区分解码峰值和空闲后仍保留的内存。计时结束时会完成当前轮。

### Linux 下对比 Qt 和 Slint 的交互延迟

准备至少两张内容不同的静态 JPEG，首图在原始大小下须能向下翻页。需要 Python 3、python-xlib、Xvfb、xauth、i3 和 xdotool。脚本在独立的 X11 显示中交替运行 Release 程序，每次使用临时配置和空的应用缓存，系统文件缓存不会清空。

```sh
python3 tools/compare_viewers.py --images long.jpg second.jpg \
  --viewers build/ImageViewer target/release/imageviewer-slint --selection-ms 700 --rounds 5
```

将 `--selection-ms` 改为 `0` 可测选中后立即打开。加上 `--first-switch` 可只测打开、首次切图和返回图库，避免缩放和上下翻页给预取留下额外时间。
`FirstRight` 单列首次切图，`Right` 统计已知翻图方向后的连续切图。加上 `--zoom-after-switch` 可在最后一张图上复查原图和上下翻页，结果标记为 `AfterSwitch`。

脚本依次测量打开、原始大小、上下翻页、适应窗口、切图和返回图库。延迟从发出按键算到画面中央采样区域最后一次变化，单位为毫秒，另等 250 ms 确认稳定。输出还包括进程峰值常驻内存（MiB）。比较同一程序的新旧构建时，保留相同文件名并放在不同目录下，脚本会逐步比对稳定后的画面区域。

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
