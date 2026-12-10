# Micasa 0.1.3

对比上一个正式版 0.1.2 的更新。

## feat

- **圆形放大镜重做**：按住 `Shift` 只显示准星和采样圈；点击图片钉住，在旁边显示 100% 放大图；松开 `Shift` 保留；再次点击/拖动或 `Esc` 收起；`Shift` 仍按住时连续点击可重新钉住；滚轮不再改变倍率。
- **双击回 fit 平滑回中**：从双击位置开始缩放，终点精确回到居中 fit；没平移过时和放大完全互逆，平移过时双击点平滑回到它在 fit 图里的位置；动画中拖动可立即接管。
- **透明 PNG 预览保留 alpha**：带透明通道的 PNG / APNG 从首帧预览、模糊占位开始就显示棋盘格，不再先闪黑。
- **超大 JPEG 的 Explorer 缩略图回退**：WIC 没有缩略图时依次尝试 1024 / 512 / 256 / 128 的 Explorer 缓存，用可用的最大尺寸做加载前模糊预览；胶片条同样生效。

## fix

- 修复放大镜采样圈与实际采样区域不一致；圆圈现在按当前缩放和实际采样图像区域计算。
- 修复双击回 fit 的起步跳动、末段甩动和不跟手；改为屏幕空间 Hermite 路径，起点锚定双击点，终点静止居中。
- 修复首次用放大镜不构建/不复用大图 tile 缓存，以及主图和放大镜并发首次建缓存可能重复切块的问题。
- 修复切块后每次全量扫缓存、负载检测反复 sleep 60ms 造成的卡顿。
- 修复透明 PNG 预览 alpha、超大 JPEG 无预览等回归。

## perf

- CMYK tile 缓存构建复用 lcms profile / transform，不再每个 tile 重建。
- 已解码 tile 增加 64MB 内存 LRU，重复 crop 不再每次读盘。
- tile 切块最多 4 线程并行，每线程独立 WIC factory / encoder。
- 缓存清理 10 分钟节流；CPU / 内存负载采样 1 秒 TTL。
- 235MP progressive JPEG 首次建缓存约 13.6s → 约 7s；二次打开局部命中缓存约 10ms。

## chore

- clippy warning 49 → 0。
- 放大镜拆到独立模块；`BuildSpec` / `DecodeRequest` / `FrameSrc` 收敛过长参数；`CacheClass` 枚举替代数字下标。
- 移除固定 100% 后无意义的 `loupe_factor` 状态。

## 安装

- **MSI**：`Micasa-0.1.3-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-0.1.3-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

---

# Micasa 0.1.3 (English)

What changed since the previous stable release, 0.1.2.

## feat

- **Reworked circular magnifier:** hold `Shift` to show only the crosshair and sample circle; click to pin it and show a 100% magnified view beside it; releasing `Shift` keeps it; click/drag again or `Esc` dismisses; clicking again while `Shift` is held re-pins it; the wheel no longer changes magnification.
- **Smooth double-click return to fit:** zoom-out starts from the clicked point and ends exactly at a centred fit. With no panning it is the exact reverse of zoom-in; after panning the clicked point glides back to its position in the fit image. Dragging interrupts the animation immediately.
- **Transparent PNG preview keeps alpha:** alpha PNG / APNG now shows the checkerboard from the first preview and blurred placeholder instead of flashing black.
- **Explorer thumbnail fallback for huge JPEGs:** when WIC has no thumbnail, try Explorer cache sizes 1024 / 512 / 256 / 128 and use the largest available for the blurred loading preview; the filmstrip uses the same fallback.

## fix

- Fixed the magnifier sample circle not matching the actual sampled area; it now follows the current zoom and real sample region.
- Fixed the start jump, end swing and non-cursor feel when double-clicking back to fit; replaced with a screen-space Hermite path anchored at the click and settling at the exact centre.
- Fixed the magnifier not building/reusing the large-image tile cache on first use, and duplicate tile builds when the main view and magnifier race.
- Fixed full cache rescans after every tile build and repeated 60 ms sleeps in load sampling.
- Fixed regressions in transparent PNG preview alpha and huge JPEGs without previews.

## perf

- CMYK tile cache builds reuse the lcms profile / transform instead of rebuilding per tile.
- Decoded tiles use a 64 MB in-memory LRU; repeated crops no longer hit disk every time.
- Tile encoding runs on up to 4 threads with a separate WIC factory / encoder per thread.
- Cache cleanup is throttled to once every 10 minutes; CPU / memory load sampling has a 1 s TTL.
- 235 MP progressive JPEG first cache build: about 13.6 s → about 7 s; second open local cache hit: about 10 ms.

## chore

- clippy warnings: 49 → 0.
- Magnifier moved to its own module; `BuildSpec` / `DecodeRequest` / `FrameSrc` shorten long argument lists; `CacheClass` enum replaces numeric indices.
- Removed the now-meaningless `loupe_factor` state after fixing magnification at 100%.

## Installation

- **MSI:** `Micasa-0.1.3-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-0.1.3-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
