# Micasa 0.1.6

对比上一个正式版 0.1.5 的更新。

## feat

- **大图浏览重做**：放大视图改用按 LOD 层级管理的 tile 金字塔缓存，直接按当前显示倍率解码所需 mip 分辨率（50% 用 1/2 层、25% 用 1/4 层，非整数倍率在相邻两级间连续混合），避免 GPU 缩小高分辨率纹理产生噪点或清晰度台阶。GPU 只保存当前视口和前瞻环所需层级，按层 LRU 淘汰，活动集合永不淘汰；GPU 预算默认约 192MB，并通过 DXGI `QueryVideoMemoryInfo` 按显存预算/压力自动缩放。调度按硬优先级：当前可见视口 → 拖动方向外圈前瞻 → 其余外圈；可见 tile 可抢占外圈 worker，待上传队列也按可见性排序。每个瓦片从实际上传时刻独立淡入 160ms，缩放目标变化立即按目标视口预取，双击 fit→100% 柔和淡入高清层；缩回 base 足够清晰时整层隐藏并保留缓存。达到缓存阈值的超大/耗时图片（包括超大 Baseline/CMYK JPEG、Progressive JPEG）由独立后台 builder 一次性全图解码并建磁盘 tile 缓存，带内存门槛、低优先级和切图取消，建好后在线 worker 只读磁盘缓存。
- **缩放/平移手感**：拖动松手带有轻微保守惯性（约 0.1s 指数衰减，最大滑行约 90 DIP，可随时打断）；滚轮/键盘缩放使用 log 空间平滑，无过冲、锚点稳定，遵循系统关闭动画。
- **邻居预览预取**：当前图稳定空闲后自动在后台预取前后各一张低清预览（独立 2 张 LRU，约 ≤24MB，无需设置），第一下方向键或普通翻页可先显示占位再升级 base；长按连翻仍跳过预览、第二张起硬切并等待主帧。
- **流式动画**：GIF / APNG / 动画 WebP 首帧立即上屏播放，后台按序解码后续帧（约 4 帧预读窗口）；超过帧数/字节预算时改用有界帧环，循环回开头自动从文件重流；源文件改为流式读取，不再整份压缩数据常驻内存，SVG/SVGZ 加入 32MB 大小与解压上限。
- **详情面板与加载状态**：EXIF/文件属性移到后台线程，按 `(路径, generation, 尺寸)` 校验，快速连翻只显示最终停留图的正确详情；直方图仅详情可见时按需计算；详情面板静态内容做离屏缓存。高清 tile 加载与一次性缓存构建期间恢复加载圆圈（可见视口覆盖完成后切对勾，外圈预取不触发）。
- **背景与功耗**：毛玻璃底图按需启动，刷新/模糊放到后台 worker 并用 generation 丢弃过期结果，完成后交叉淡入；图片模糊背景动画帧限 12fps；WUC 亚克力模糊滑块 40ms 防抖；空闲时主定时器降到 5Hz 并结束 1ms 计时精度，最小化停表，加载/动画/惯性/拖动时恢复高刷；主题检查降到 10s 并响应电源事件。
- **设置保存与窗口**：滑块/取色器拖动只实时预览，鼠标抬起/动作完成/关闭设置时提交保存一次，异常未抬起有 800ms 兜底；INI 原子写入；设置变更按类别脏检查；设置窗口复用主窗口 D3D11/D2D 设备，正确处理 `WM_SIZE` / `WM_DPICHANGED`。
- **资源与性能**：大图上传后按预算丢弃 CPU 像素副本，crop 上传后释放 CPU 像素，base 与 tile 构建共享像素；新增可复用大像素缓冲池、旋转缓冲复用；CMYK/ICC 提取与转换器缓存，大图 CMYK 分条并行转换；文件方向/可旋转/渐进式/APNG 探测缓存；GPU 纹理池复用与每帧上传限额；缩略图按数量+96MB 字节循环淘汰并回收纹理；后台扫描/缩略图/详情/预取/tile/磁盘构建统一 EcoQoS 分级与队列合并/有界化；监听低内存通知并收缩缓存，最小化/失焦回收非必要缓存与全景纹理。

## fix

- 设置拖动不再触发文件夹重扫、清空缩略图、重建底片条或强制重居中；`CacheSample` 仅在采样改变时写入设置。
- 修复设置面板滚动后隐藏的滑块/开关/色块/info 图标仍可能拦截点击的问题，header 与 footer 按钮保持优先。
- 修复多文件/超长路径拖放时的固定缓冲越界风险，动态查询路径长度并明确打开第一个文件。
- 修复全景纹理离开全景/切图/最小化后未释放及纹理上限过大的问题。
- 修复日志每行重新打开并刷盘、实心画刷/渐变资源无上限累积、取色器 HSV 位图每帧重算等问题；日志改为持久缓冲，默认模式过滤高频调试行。
- 修复自然排序反复分配字符串、目录缓存写入无谓 `fsync`、tile `used` 时间戳高频写入的问题。
- 修复设置窗口跨 DPI/改变大小时的画布尺寸与点击错位；缩略图裁剪从只删一张改为按预算循环淘汰；后台 worker 队列溢出/积压风险修复。

## 安装

- **MSI**：`Micasa-0.1.6-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-0.1.6-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

---

# Micasa 0.1.6 (English)

Changes since the previous stable release, 0.1.5.

## feat

- **Reworked large-image viewing:** zoomed views now use a per-LOD tile pyramid that decodes directly at the mip resolution needed for the current display scale (1/2 layer at 50%, 1/4 at 25%, continuous blending between adjacent levels otherwise), avoiding GPU minification noise and sharpness steps. The GPU stores only levels needed by the active viewport and lookahead ring, with per-level LRU eviction where active entries are never evicted; the GPU budget defaults to ~192 MB and adapts via DXGI `QueryVideoMemoryInfo`. Scheduling uses strict tiers — visible viewport, forward ring in the drag direction, remaining outer ring — with visible tiles able to preempt ring workers and pending uploads ordered by visibility. Each tile fades in independently over 160 ms from upload; zoom targets prefetch immediately and double-click fit→100% fades the high-res layer as a batch; the tile layer hides while keeping its cache once base is sharp enough. Cache-worthy large images (including huge Baseline/CMYK JPEG and Progressive JPEG) are decoded once by an independent background builder into the disk tile cache with a memory guard, low priority and navigation cancellation; online workers then read only that cache.
- **Zoom/pan feel:** a short conservative pan inertia after release (~0.1 s exponential decay, max ~90 DIP, interruptible at any time); wheel/keyboard zoom smooths in log space without overshoot, keeps the anchor stable and honours disabled system animations.
- **Neighbour preview prefetch:** after the current image settles, a low-priority background worker prefetches lightweight previous/next previews (separate 2-entry LRU, about ≤24 MB, no setting). The first arrow key or normal page turn can show the placeholder before base; long-press navigation still skips previews, hard-cuts from the second image and waits for the main frame.
- **Streaming animations:** GIF / APNG / animated WebP show and play the first frame immediately while later frames are decoded in order in the background (~4-frame read-ahead). Above the frame-count/byte budget, playback switches to a bounded frame ring and re-streams from the source when looping; source files are read as streams instead of keeping whole compressed files in memory, and SVG/SVGZ gain 32 MB input/decompression caps.
- **Details panel and loading state:** EXIF/file properties load on a background thread with `(path, generation, dimensions)` validation, so rapid navigation only shows correct info for the final image; the histogram is computed on demand only while details is visible; the static details panel is cached off-screen. The loading spinner returns during high-res tile loading and one-shot cache building (settles with a check once the visible viewport is covered; outer-ring prefetch does not trigger it).
- **Background and power:** Glass desktop capture starts on demand, refresh/blur runs on a background worker with generation-discarded results and cross-fade; Image blur updates at most 12 fps during animations; WUC acrylic blur slider is debounced 40 ms; when idle the main timer drops to 5 Hz and ends 1 ms timer precision, stops on minimize and returns to full rate for loading/animations/inertia/drag; theme polling drops to 10 s and handles power events.
- **Settings persistence and window:** sliders/colour pickers preview live without writing to disk and commit once on mouse-up/action/close, with an 800 ms fallback and atomic INI writes; setting changes are dirty-checked per category; the settings window shares the main D3D11/D2D device and handles `WM_SIZE` / `WM_DPICHANGED`.
- **Resources and performance:** large-image CPU copies are dropped by budget after upload, crops release CPU pixels and base/tile building share pixels; reusable large-pixel buffer pool and rotation buffer reuse; CMYK/ICC extraction and converter caches with row-parallel conversion for large CMYK images; orientation/rotate-support/progressive/APNG probe caches; GPU texture pool reuse and per-frame upload limits; thumbnails evict in a loop by count + 96 MB bytes and recycle textures; scan/thumbnail/details/prefetch/tile/disk-build workers use EcoQoS tiers plus coalescing/bounded queues; Windows low-memory notifications trim caches, and minimize/focus loss reclaims non-essential caches and panorama textures.

## fix

- Dragging settings sliders no longer triggers folder rescans, clears thumbnails, rebuilds the filmstrip or forces recentring; `CacheSample` writes settings only when the sample changes.
- Fixed hidden scrolled settings controls (sliders/toggles/swatches/info icons) intercepting clicks; header and footer buttons keep priority.
- Fixed drag-and-drop with multiple files or very long paths: path lengths are queried dynamically and multi-file drops explicitly open the first file.
- Fixed panorama texture retention after leaving panorama/navigation/minimize and unified texture limits.
- Fixed per-line log file open/flush, unbounded solid/gradient resource growth and per-frame HSV picker regeneration; logging now uses a persistent buffer and filters noisy debug lines by default.
- Fixed natural-sort string allocations, unnecessary `fsync` on folder cache writes and high-frequency tile `used` timestamp writes.
- Fixed settings window canvas sizing/hit testing across DPI changes and sizes; thumbnail trimming now evicts by budget in a loop; background worker queue overflow/backlog risks addressed.

## Installation

- **MSI:** `Micasa-0.1.6-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-0.1.6-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
