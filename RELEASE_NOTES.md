# Micasa 0.1.2

对比上一个正式版 0.1.1 的更新。

## 大图性能

- **progressive JPEG / 超大 TIFF / 静态 PNG**：第一次 100% 解码后切 1024px tile 缓存；之后局部浏览只读附近块，远距离拖动不再每次重解整张图。第二次打开 fit 直接读缓存 base。
- **alpha tile**：带透明通道的静态 PNG / RGBA TIFF 使用无损 PNG tile，保留 alpha；不透明图继续用 JPEG tile。
- **自适应缓存阈值**：按这台机器的实际解码耗时和格式学习 `cache_ms_mp_*`，结合 CPU / 可用内存决定是否建缓存；慢机自动缓存更小的图，快机不为快速 PNG 浪费磁盘。
- 缓存按源文件大小、mtime、方向失效；7 天未用或总量超过 2GB 自动清理，切块完成后也会检查上限。
- 当前图的 WIC decoder 会话复用；局部 crop 边距加大，短幅拖动更少触发重解码。
- **长按方向键更稳**：解码线程处理当前图时等待当前帧上屏，不再因 300ms 超时反复丢大图；15 秒硬超时兜底。

## 浏览与全景

- **方向键**：单击保留新图进入过渡；长按从第二张起硬切，松开立即停止；慢机不积压、不丢帧。
- **360° 全景**：进入后按文件名 hash 决定方向缓慢自动环视；拖动、点击或滚轮立即停止，鼠标悬停移动不打断。打开 2:1 全景直接进入球面，不再先闪平面预览。
- **透明 PNG**：带 alpha 的 PNG / APNG 以 fit 打开时按 50% 尺寸显示。
- **动画 WebP**：自动播放，帧时长读取文件 ANMF；方向键按文件切换，不再逐帧翻页；不依赖外部解码库。

## 界面与设置

- **详情面板**：左侧标签、右侧值两列布局；补充名称、路径、创建时间；长文件名/路径自动换行，行距收紧，“文件 / 拍摄 / 位置”标题更大更亮；直方图改为 2:1。
- **背景设置**：简化为亚克力 / 当前图片模糊 / 纯黑；亚克力和图片模糊支持亮度、透明度滑块，叠加色支持预设和弹出式 HSV 取色对话框，取消恢复原色。
- **启动全屏**：新增“启动时全屏”开关。
- **格式排序**：默认未勾选的格式（WebP 动画 / HEIC / AVIF / RAW 预览）统一放到设置列表后面。
- 设置自动迁移到新版；旧配置不需要手动清理。

## 格式兼容

- **CMYK 100% 颜色**：100% 视口裁剪统一走 lcms2，和预览图颜色一致，不再偏色或发黑。
- **macOS 元数据**：跳过 `._` 开头的 AppleDouble 文件；显式打开时提示“这是 macOS 元数据文件，不是图片”。
- 静态 PNG、RGBA TIFF、progressive JPEG、动画 WebP 均可直接浏览。

## 安装

- **MSI**：`Micasa-0.1.2-x64.msi`，默认安装到 `C:\Program Files\Micasa`；安装器不再附带 README、截图和 logo，只保留运行文件和授权/第三方声明。
- **便携版**：`Micasa-0.1.2-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

## 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者。
- 360° 全景默认 4096 长边纹理；8K 源图会降采样，暂不分块。
- RAW 只显示内嵌 JPEG 预览；没有可用预览的 RAW 会提示，不做完整解码。
- 超大 CMYK TIFF 首次 fit 解码仍可能需要几秒；100% 视口裁剪和旋转很快。
- WebP / HEIC / AVIF 需要 Microsoft Store 解码器；安装向导为英文，应用内支持中英双语。
- 动画 WebP 的帧会全部缓存；超大动画受内存限制，超过上限时只显示首帧。
- 带 CMYK+alpha 的 TIFF 暂不建 tile 缓存；多页 TIFF 目前只为第 0 页建缓存。

---

# Micasa 0.1.2 (English)

What changed since the previous stable release, 0.1.1.

## Large-image performance

- **Progressive JPEG / large TIFF / static PNG:** the first 100% decode builds a 1024 px tile cache. Later crops read only nearby tiles instead of re-decoding the whole image; the next fit open reads a cached base image.
- **Alpha tiles:** static PNG and RGBA TIFF use lossless PNG tiles to preserve transparency; opaque images keep JPEG tiles.
- **Adaptive cache threshold:** the app learns `cache_ms_mp_*` from measured decode time on this machine and combines it with CPU / free memory. Slow machines cache smaller images; fast machines do not waste disk on fast PNGs.
- Cache entries invalidate by source size, mtime and orientation. Entries unused for 7 days, or above the 2 GB cap, are removed automatically; the cap is also checked after each cache build.
- The current image reuses one WIC decoder session; crop margins are larger, so short pans trigger fewer re-decodes.
- **Stable hold-to-navigate:** while the decoder is working on the current image, hold waits for that frame instead of repeatedly discarding large decodes after 300 ms. A 15 s hard timeout prevents a truly broken image from freezing navigation.

## Viewing and panorama

- **Arrow keys:** a single tap keeps the new-image transition; holding switches instantly from the second image and stops immediately on release. Slow machines no longer drop frames or fall behind.
- **360° panorama:** on entry it drifts slowly in a direction chosen from the filename hash; drag, click or wheel stops it, while hovering does not. 2:1 panoramas enter spherical view immediately with no flat preview flash.
- **Transparent PNG:** alpha PNG / APNG opened at fit is shown at 50% of fit size.
- **Animated WebP:** autoplays using WIC frames and ANMF timing; arrow keys switch files instead of stepping frames. No external decoder is bundled.

## UI and settings

- **Details panel:** two-column label/value layout with name, path and created time; long names/paths wrap, row spacing is tighter, and “File / Shooting / Location” headings are larger and brighter. The histogram is 2:1.
- **Backgrounds:** simplified to Acrylic / blurred current image / Black. Acrylic and image blur expose brightness and opacity sliders; tint supports presets and a modal HSV colour picker with Cancel/Apply.
- **Start fullscreen:** new “Start fullscreen” toggle.
- **Format order:** formats that are off by default (WebP animation / HEIC / AVIF / RAW preview) are placed at the end of the settings list.
- Settings migrate automatically to the new version.

## Format compatibility

- **CMYK 100% colour:** 100% viewport crops use lcms2 consistently with the preview, eliminating colour shifts and black output.
- **macOS metadata:** `._` AppleDouble files are skipped; opening one explicitly says it is macOS metadata, not an image.
- Static PNG, RGBA TIFF, progressive JPEG and animated WebP are supported directly.

## Installation

- **MSI:** `Micasa-0.1.2-x64.msi`, installed to `C:\Program Files\Micasa` by default. The installer no longer ships README, screenshots or the logo; only application files plus licence/third-party notices.
- **Portable:** `Micasa-0.1.2-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.

## Known limitations

- The installer and exe are unsigned; SmartScreen may warn.
- 360° panoramas use a 4096-long-side texture by default; 8K sources are downsampled and not tiled yet.
- RAW shows the embedded JPEG preview only; RAW without a usable preview reports an error and is not fully decoded.
- Very large CMYK TIFFs may still take a few seconds on the first fit decode; 100% crops and rotation are fast.
- WebP / HEIC / AVIF require Microsoft Store codecs; the installer wizard is English while the app UI is bilingual.
- Animated WebP frames are all cached; very large animations are limited by memory and fall back to the first frame above the cap.
- TIFFs with CMYK+alpha are not tile-cached yet; multi-page TIFF currently caches page 0 only.
