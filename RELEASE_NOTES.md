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
