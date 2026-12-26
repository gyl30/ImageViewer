# 图库、预览和缩放的不变量

## 证明的边界

[验证程序](../tools/verify_invariants.cc)用 Z3 查询“前提成立且结论不成立”是否可满足。仅在所有查询均为 `unsat` 时返回成功。模型使用无界整数和实数。它不解析 C++ 或 Rust 源码，无法排除实现中的类型转换、舍入、时序或平台差异。

| 性质 | 前提与推导 | 实现检查 |
|---|---|---|
| 放置次序 | 当前最矮列高不超过上限且卡片高度为正。更新该列后，各列都不低于旧最小值，故顶边非递减。 | Qt `generated_navigation`、Rust `incremental_reflow_matches_full_layout_and_linear_visibility` |
| 前缀底边 | 初始前缀为空。每次取旧最大值与新底边的最大值，已纳入的底边仍有上界。删除后旧上界可以偏大。 | Qt `tall_image_stays_visible` |
| 左右选图的两条剪枝规则 | 已找到紧邻列，候选中心纵距为 d。若前缀最大底边小于 y−d，或下一个顶边大于 y+d，未检查的对应一侧均不可能出现更近或等距的候选。等距时保留较小索引。 | Qt `generated_navigation` 逐项与穷举对照，覆盖删除后等待重排的空列 |
| 删除后的三条性质 | 原长度大于 1，当前索引和删除索引都有效。新索引合法，未删除的当前项身份不变，剩余项目相对次序不变。仅剩一项时关闭预览由测试覆盖。 | Qt `generated_list_changes`、Rust `preview_tracks_append_detach_and_delete` |
| 单步翻页 | 非空列表、合法索引、步长 ±1。越界时保持当前位置与夹紧到边界等价。循环播放不适用。 | Rust `keyboard_navigation_respects_boundaries_and_fullscreen` |
| 缩放与拖动两条性质 | 正比例缩放在裁剪前保持锚点的图片坐标。拖动裁剪后，小图居中，大图沿所测轴覆盖视口。 | Rust `zoom_keeps_cursor_anchor_and_drag_respects_image_edges` |

## 已复现的反例

- 布局已清空但仍有选中项。空布局收到索引 0 和上箭头时，原实现越界。现在等待新布局。
- 宽 1280 的六列布局，视口为 `(0, 0, 0, 11)`。旧逻辑返回六项。现在只返回有正面积交集的项。
- 宽 220 的单列布局，1,001 张 1×1024 图片后接一张 4096×1 图片。单精度下顶边加一仍等于顶边。现在至少推进到下一个可表示值。
- Qt 窗口宽度不超过两侧边距之和时，原公式给出非正列宽。现在可用宽度下限为 1。
- 工具栏变窄时，按钮位置可能改变。保存位置无法保证激活原命令，禁用项也不能默认激活“返回”或“更多”。见 [X11 回放](../tools/ui-fuzz.sh)。

### 未解决的反例：单列高度饱和

Qt 布局的顶边非递减，并不保证同列图片永远不重叠。视口宽 439 时只排一列，列宽 419。每张图的原始尺寸为 1×100，排版高度 41,900，间距 10。第 i 张的顶边按从零开始的索引计算，为 `min(10 + i × 41910, 2000000000)`。在 Release 版中用 47,724 条元数据调用 `add_images` 和 `layout_models(439)`，等布局完成后得到以下结果，无需加载像素。

| 从零开始的索引 | 顶边 | 底边 |
|---:|---:|---:|
| 47720 | 1999945210 | 1999987110 |
| 47721 | 1999987120 | 2000029020 |
| 47722 | 2000000000 | 2000041900 |
| 47723 | 2000000000 | 2000041900 |

场景底边为 2,000,000,050。最后两张卡片完全重叠，倒数第三张已部分超出滚动范围。直接取消高度上限会重新引入整型坐标溢出的风险。完整修复需要把图库逻辑坐标与 Qt 可滚动区域分开。

## 历史缺陷与证据

在 `1637d0e` 的 215 个提交中，按下列条件找到 65 个候选提交，按风险分组。一个提交可包含多个修复，关键字也会漏掉未写明修复的提交。表中“部分”只说明相关行为有生成测试，不代表该提交中的全部问题都已转换。Rust 属性不能替代 Qt 的原生回归。

```sh
git log 1637d0e --format='%h %s' --extended-regexp --grep='^fix|修复|修正|避免|防止|解决'
```

| 行为和历史提交 | 验证状态 |
|---|---|
| 跨行长图、全景图、边界、重排  e919e9a 6ab534d c475431 8e25bd1 18ee03e 7b0aa1f | 部分。随机长宽、分批与重排对照、线性可见性和邻居对照。异步代次另有 `latest_layout_width`。 |
| 删除、选中项、切换目录、预览列表  59c1f35 65bec5d 97c61ad 7ce8d2a b384a4b 887b269 | 部分。随机追加、删除、重排、翻页。原生焦点、滚动范围和共享内存另有 `remove_focused_image_while_inactive`、`clear_resets_scroll_range`、`catalog_snapshot_is_shared`。 |
| 旋转、缩放、边界、全屏、焦点、文件名  7d57a20 bee49e7 bc12a65 789795c 27865c7 8e664c4 9dff7f0 c1235fd 22186fb | 部分。随机变换、按键、窗口宽度和文件名。弹窗外观、恢复窗口状态及主题仍依赖原生测试。 |
| 五种格式、原生缩略图、方向、资源限制  7dbcffd 9fb6fd5 83aef49 934888a 93b3237 ed1f945 b2d826b ebd745b | 部分。生成有效图片，穷举八种 EXIF 方向的尺寸，DPI、分配上限和像素复用另用固定案例。 |
| 缓存与同路径替换  6a2893d d266361 9dfd9e4 | 部分。随机版本和尺寸、枚举动图替换时刻。若路径、大小和时间戳都相同，版本模型无法区分不同内容。 |
| 取消、扫描、排队、失败、加载生命周期  e8d87a3 7a75887 eebcdaa 4c6d277 ef75f83 0dccec9 9a8c6c1 fa09655 1b38742 | 部分。随机替换未读流。Qt 的完成通知、优先级、并发和资源计数仍需 `loader_failure_finishes`、`foreground_is_serial` 等固定场景。 |
| 最近记录、路径、排序与回收站  aba91da 1d46eed 2d7a996 383633b 1a3ae6c 9d91a32 | 部分。随机最近列表和文件名。系统文件管理器、桌面回收站、区域设置、单位格式及失效路径未全面生成。 |
| 关闭、清理和析构  4833526 a0d7761 7108df1 2cdac8d 96b0e04 daef139 | 固定场景与内存检查工作流。未穷举线程调度。 |
| 加载提示、错误、主题与空状态  94abac4 1f45c8f 859a113 c5af028 | 仍有固定场景和视觉验收。 |
| 安装、跨平台部署、验收工具  0d0bb8f c8ec665 5753654 3823015 8e69cd2 e5dbb75 71bcd9a 16d3ac6 | 各平台工作流或验收脚本。尚未逐项转为属性测试。 |

## 复跑

需要 Z3 开发包。验证程序使用单独的可执行文件，应用无需链接 Z3。

```sh
c++ -std=c++17 tools/verify_invariants.cc -lz3 -o /tmp/iv-verify
/tmp/iv-verify
PROPTEST_RNG_SEED=20261226 PROPTEST_CASES=10000 cargo test --locked --workspace
cargo test --release --locked -p imageviewer-core --lib switch_gallery -- --ignored --nocapture
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=ON
cmake --build build --target imageviewer_tests
ctest --test-dir build --output-on-failure
IV_NAV_BENCH=100000 QT_QPA_PLATFORM=offscreen build/gallery_test generated_navigation -iterations 1 -median 7
```

Rust 基准从已构建的十万条元数据开始。计时包含从图库切到预览快照、销毁旧图库和读取每隔 100 张的路径长度。快照在计时结束后释放，保留原有宽、高和文件大小字段。Qt 基准从已排版的列表中间开始，以种子 371 执行 512 次方向选图，包含视口和选中项更新。两项都不含文件扫描、图片解码和屏幕呈现。
