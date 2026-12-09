# Micasa 0.1.2 beta.10

0.1.1 以来的反馈修正，仍是测试版；验收通过后发布正式版。

## 大图性能

- **progressive JPEG tile 缓存**：首次 100% 全解后切 1024px 块并缓存；之后只读附近块，远距离拖动不再每次重解整张图。
- **超大 TIFF tile 缓存**：319MB / 119MP CMYK LZW TIFF 首次 100% 全解后切块约 7.2s，缓存 14.7MB；第二次打开 fit 读 base，100% crop 直接命中 tile。
- **alpha tile**：静态 PNG / RGBA TIFF 使用无损 PNG tile，保留透明通道；不透明图继续用 JPEG tile。缓存升到 v2。
- **自适应阈值**：`settings.ini` 记录 `cache_trigger_ms` 和按格式学习的 `cache_ms_mp_*`；慢机器自动缓存更小的图，快机器不为快速 PNG 浪费磁盘。
- **负载感知**：CPU >65% 或可用内存不足时推迟建缓存，不采样；切块线程用低于普通优先级。采样至少 2 个后才拒绝 3× 离群值，变化小于 12% 不写回，避免阈值抖动。
- **长按修复**：解码线程正在处理当前图时，长按等待当前帧上屏，不再 300ms 反复切图丢弃解码；15 秒硬超时兜底。
- **直方图**：3:2 试装后偏占地方，最终改为 2:1。
- **详情信息**：左侧标签、右侧值两列；长文件名/路径自动换行，补充名称、路径、创建时间；行距收紧，“文件 / 拍摄 / 位置”标题调大提亮。
- **缓存上限**：每次切块成功后立即检查 2GB 上限，长会话也生效。
- 当前图的 WIC decoder 会话复用；fit 后的全解少一次重新打开/扫描。
- 首次切块期间全图暂留内存，短幅平移直接切片；切完释放。
- 第二次打开 fit 直接读 base.jpg，不再走 progressive 解码。
- 缓存放在 `%LOCALAPPDATA%\micasa\tiles-v1`，按源路径/大小/mtime/方向失效；7 天未用或总量超过 2GB 清理。
- 所有格式的局部 crop 边距从 15% 提高到约 35%，短幅平移更少触发重解码。

## 修正

- **方向键过渡**：单击保留“新图进入”过渡；长按从第二张起瞬时切换，不再因动画吃掉图片；切图等新帧真正上屏后再前进，慢机不积压。
- **CMYK 100% 颜色**：100% 视口裁剪统一走 lcms2，和预览图颜色一致，不再偏色或发黑。
- **全景预览**：2:1 全景图直接进入全景模式，不再先闪一下平面预览。
- **界面防闪烁**：长按连翻时详情卡片、按钮组和文件名不再逐帧闪烁。
- **慢机长按**：当前主帧未上屏时暂停推进，超时才放行，避免画面卡住而导航状态还在前进。
- **透明 PNG**：带 alpha 的 PNG / APNG 以 fit 打开时按 50% 尺寸显示，给透明边缘留出背景空间。
- **全景自动环视**：进入 360° 全景后按文件名 hash 决定方向，缓慢自动转动；只有拖动、点击或滚轮才停止，鼠标悬停移动不会打断。
- **动画 WebP**：WIC 已能提供全部帧，直接缓存并复用 GIF / APNG 播放循环，按 ANMF 帧时长自动播放，不引入外部解码库；方向键不再逐帧翻页。
- **macOS 元数据**：跳过 `._` 开头的 AppleDouble 文件；显式打开时提示“这是 macOS 元数据文件，不是图片”，不再误报缺少 WebP 扩展。

## 设置

- **背景模式简化为亚克力 / 当前图片模糊 / 纯黑**，去掉 Mica、Mica Alt 和带色亚克力。
- 亚克力和图片模糊增加**亮度、透明度**滑块；叠加色支持预设，自定义颜色改为弹出式 HSV 取色对话框，拖动实时预览，取消恢复原色，应用后持久化。
- 新增**启动时默认全屏**开关。
- 默认未勾选的格式（WebP 动画 / HEIC / AVIF / RAW 预览）统一排到格式列表后面。
- 设置版本升到 v10，老配置自动迁移。

## 安装

- **MSI**：`Micasa-0.1.2-beta.2-x64.msi`
- **便携版**：`Micasa-0.1.2-beta.2-portable-x64.zip`

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

## 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者。
- 360° 全景默认 4096 长边纹理；8K 源图会降采样，暂不分块。
- RAW 只显示内嵌 JPEG 预览；没有可用预览的 RAW 会提示，不做完整解码。
- 超大 CMYK TIFF 首次 fit 解码仍可能需要几秒；100% 视口裁剪和旋转很快。
- WebP / HEIC / AVIF 需要 Microsoft Store 解码器；安装向导为英文，应用内支持中英双语。
- 动画 WebP 的帧会全部缓存；超大动画受内存限制，超过上限时只显示首帧。

---

# Micasa 0.1.1

0.1.0 以来的功能更新。

## 新增

- **360° 全景浏览**：2:1 equirectangular 图自动进入全景模式，窗口和全屏都支持；鼠标拖动转向，滚轮调 FOV，`0` 复位，`P` / `Esc` 退出；右上角显示 `360°`，双击在 75° 与 35° FOV 之间切换；详情面板打开时取景中心同步左移。全景纹理按 4096 长边单独解码。
- **常见 RAW 预览**：CR2 / CR3 / NEF / NRW / ARW / SR2 / SRF / RAF / DNG / ORF / RW2 / RWL / PEF / SRW 统一显示相机内嵌的 JPEG 预览，只读预览、不做完整 RAW 解码；默认不在目录里跟踪，可在设置里勾选“RAW 预览”；RAW 预览不提供旋转。
- **圆形放大镜**：按住 `Shift` 显示、松开隐藏；点击图片定位，移动鼠标不触发重解码；2× / 4× / 8× 用滚轮切换；圆形裁剪、描边和十字准星，高清 loupe 未到时先用当前主图区域占位。
- **背景模式**：亚克力（默认）/ Mica / Mica Alt / 带色亚克力 / 当前图片模糊 / 纯黑；窗口和全屏使用同一套背景；带色亚克力可选自动、蓝、紫、绿、橙、粉；图片模糊随当前图片更新，模糊后压暗并按比例铺满。
- **打印**：`Ctrl+P` 或胶囊里的打印按钮，支持单图 / 当前页、系统打印对话框、A4 / Letter / PDF。
- **快捷键帮助**：三点菜单或 `F1` 打开，三列紧凑布局，列出导航、缩放、全景、放大镜、打印等快捷键。
- **上下键缩放**：↑ 放大、↓ 缩小，每次 1.1×，以视口中心为锚点。
- **长按方向键加速**：第一次立即切一张，之后逐渐加快，约 2 秒达到最快；按解码节奏推进，松开、失焦、菜单或到边界都会停止；多页 TIFF 同样适用。
- **隐藏快捷键 `Ctrl+I`**：当前图片反色，再按恢复；切图自动恢复正常。
- **目录缓存与首帧**：大文件夹首次打开先显示当前图，目录后台扫描；再次打开命中本地列表缓存。2951 个文件的目录扫描约 10–35 ms。
- **底片条缩略图优化**：优先使用内嵌缩略图；请求从当前项向两侧扩散；滚动时不堆积旧请求，冷文件夹 12 张缩略图 0.4 秒内出现。

## 改进与完善

- **CMYK / ICC 颜色处理修正**：修正 CMYK 图像在缩放、裁剪和缩略图路径下的偏色与透明通道问题。
- **旋转完善**：已解码图像直接原地旋转，不等待重新解码；RAW 预览隐藏旋转入口，避免写坏容器。
- **详情面板**：补充 RAW 预览状态和文件信息展示；全景模式下打开详情面板时，取景中心随内容区左移。
- **加载反馈**：主图、任意倍率 crop、refine、旋转重解码和 100% 大图加载都复用同一套加载动画；150ms 内完成不显示，避免闪烁。
- **背景与徽标**：窗口 / 全屏背景统一；`360°` 和 `RAW 预览` 徽标跟随控制层显示、隐藏，详情面板打开时移到面板左上角。
- **打印入口**：打印按钮放进胶囊，三点菜单保持为设置 / 快捷键帮助 / 语言 / 关于。
- **安装包瘦身**：安装向导位图改为 8 位调色板并启用高压缩，MSI 体积降到约 1.4 MB。

## 安装

- **MSI**：`Micasa-0.1.1-x64.msi`，默认安装到 `C:\Program Files\Micasa`，可选桌面快捷方式、图片打开方式、HEIC / AVIF 打开方式和 CR2 预览打开方式
- **便携版**：`Micasa-0.1.1-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

## 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者。
- 360° 全景默认 4096 长边纹理；8K 源图会降采样，暂不分块。
- RAW 只显示内嵌 JPEG 预览；没有可用预览的 RAW 会提示，不做完整解码。
- 超大 CMYK TIFF 首次 fit 解码仍可能需要几秒；100% 视口裁剪和旋转很快。
- WebP / HEIC / AVIF 需要 Microsoft Store 解码器；安装向导为英文，应用内支持中英双语。

---

# Micasa 0.1.1 (English)

Feature update since 0.1.0.

## New

- **360° panorama:** 2:1 equirectangular images enter panorama mode automatically in window or fullscreen; drag to look around, wheel to change FOV, `0` to reset, `P` / `Esc` to exit, with a `360°` badge in the top-right and double-click toggling 75° / 35° FOV. The panorama centre shifts with the details panel. The panorama texture is decoded separately at 4096 long side.
- **Common RAW previews:** CR2 / CR3 / NEF / NRW / ARW / SR2 / SRF / RAF / DNG / ORF / RW2 / RWL / PEF / SRW show the embedded JPEG preview only; no full RAW decoding. RAW files are not tracked in folders by default; enable “RAW preview” in Settings. RAW previews cannot be rotated.
- **Circular magnifier:** hold `Shift` to show, release to hide; click the image to place it, and mouse movement does not trigger re-decoding. Wheel switches 2× / 4× / 8×. Circular clip, border and crosshair; the current image region is shown while the high-resolution crop loads.
- **Background modes:** Acrylic (default) / Mica / Mica Alt / tinted acrylic / blurred current image / Black. Window and fullscreen share the same mode; tinted acrylic offers Auto, Blue, Purple, Green, Orange and Pink; image blur follows the current image, is box-blurred, darkened and scaled proportionally.
- **Printing:** `Ctrl+P` or the print button in the capsule; single image / current page, system print dialog, A4 / Letter / PDF.
- **Keyboard shortcut help:** open from the three-dot menu or `F1`; compact three-column layout covering navigation, zoom, panorama, magnifier and printing.
- **Up / Down zoom:** 1.1× per step, anchored at the viewport centre.
- **Hold arrow keys to accelerate:** the first press switches immediately, then speed ramps up and peaks around 2 seconds. Navigation advances at the decoder’s pace; release, focus loss, menus or folder edges stop it. Multi-page TIFF uses the same logic.
- **Hidden `Ctrl+I`:** inverts the current image; press again to restore; switching images resets it.
- **Folder cache and first frame:** large folders show the current image first and scan in the background; reopening hits the local list cache. A 2951-file folder scans in about 10–35 ms.
- **Filmstrip thumbnail improvements:** embedded thumbnails are used first; requests spread from the current item; scrolling no longer queues stale work. A cold 12-image folder fills in under 0.4 s.

## Improvements

- **CMYK / ICC colour fixes:** corrected colour shifts and alpha handling in scaled, cropped and thumbnail CMYK paths.
- **Rotation:** decoded images rotate in memory without waiting for a re-decode; RAW previews hide the rotation entry to avoid writing into the container.
- **Details panel:** shows RAW preview state and file information; in panorama mode the view centre follows the content area when the panel opens.
- **Loading feedback:** main image, crops at any zoom, refine, rotation re-decode and 100% large-image loads share the same loading animation; loads under 150 ms stay silent to avoid flicker.
- **Backgrounds and badges:** window / fullscreen backgrounds are unified; the `360°` and `RAW preview` badges follow the controls and move to the details panel’s top-left corner when it is open.
- **Print entry:** the print button lives in the capsule; the three-dot menu remains Settings / Keyboard shortcuts / Language / About.
- **Smaller installer:** the setup bitmaps now use 8-bit palettes and high compression, bringing the MSI down to about 1.4 MB.

**Install:** `Micasa-0.1.1-x64.msi` (installs to `C:\Program Files\Micasa`, with optional shortcuts, image associations, HEIC / AVIF associations and CR2 preview association) or `Micasa-0.1.1-portable-x64.zip` (empty `micasa.ini` enables portable mode).

**Known limitations:** unsigned installer/exe (SmartScreen may warn); Windows 10/11 x64; 360° panorama uses a 4096-long-side texture and downsamples 8K sources; RAW shows the embedded JPEG preview only; very large CMYK TIFFs may still take a few seconds on first fit decode; WebP / HEIC / AVIF require Microsoft Store codecs; the installer wizard is English while the app UI is bilingual.
