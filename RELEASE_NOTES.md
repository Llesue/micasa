# Micasa 0.1.1 beta.2

一次把“看图体验”补完整的 beta 更新。

## 本次新增

- **交互修正**：全景详情面板打开时取景中心同步左移；长按方向键连翻按解码节奏推进；360° / RAW 预览徽标跟随控制层一起隐藏；任意倍率 crop / refine / 100% 大图加载都复用加载动画；背景模式合并纯黑并统一窗口/全屏效果。
- **360° 全景浏览**：2:1 equirectangular 图自动进入，窗口/全屏都支持；鼠标拖动转向，滚轮调 FOV，`0` 复位，`P` / `Esc` 退出；右上角显示 360°，双击在 75° 与 35° FOV 之间切换。全景纹理按 4096 长边单独解码。
- **常见 RAW 预览**：CR2 / CR3 / NEF / NRW / ARW / SR2 / SRF / RAF / DNG / ORF / RW2 / RWL / PEF / SRW 统一按内嵌 JPEG 预览支持，只读预览、不做完整 RAW 解码；默认不在目录里跟踪，可在设置里勾选“RAW 预览”。
- **RAW 预览不提供旋转**：胶囊里的旋转按钮在 RAW 上隐藏，避免写坏容器。
- **长按方向键加速**：第一次立即切一张，之后逐渐加快，约 2 秒达到最快；切换动画同步缩短，2 秒后直接瞬时切换。松开、失焦、菜单或到边界都会停止。
- **上下键缩放**：↑ 放大、↓ 缩小，每次 1.1×，以视口中心为锚点。
- **圆形放大镜**：按住 `Shift` 显示、松开隐藏；点击图片定位，移动鼠标不再触发重解码；圆形裁剪、描边和十字准星；2× / 4× / 8× 用滚轮切换。高清 loupe 未到时先用当前主图对应区域占位。
- **背景模式**：亚克力（默认）/ Mica / Mica Alt / 带色亚克力 / 当前图片模糊 / 纯黑。窗口和全屏使用同一套背景；带色亚克力可选自动、蓝、紫、绿、橙、粉；图片模糊随当前图片更新，三次盒式模糊后压暗，并按比例铺满，不再拉伸；Mica / Mica Alt 保留半透明桌面底。Win10 不支持 Mica 时自动回退亚克力。
- **打印按钮移到胶囊**：菜单恢复为设置 / 快捷键帮助 / 语言 / 关于；`Ctrl+P` 保留。
- **快捷键帮助**：三点菜单或 `F1` 打开，列出导航、缩放、全景、放大镜、打印等快捷键。
- **隐藏快捷键 `Ctrl+I`**：当前图片反色，再按恢复；切图自动恢复正常。
- **底片条缩略图优化**：优先使用内嵌缩略图；请求从当前项向两侧扩散；滚动时不堆积旧请求。冷文件夹 12 张缩略图 0.4 秒内出现。
- **目录缓存与首帧**：大文件夹首次打开先显示当前图，目录后台扫描；再次打开命中本地列表缓存。2951 个文件的目录扫描约 10–35 ms。

## 安装

- **MSI**：`Micasa-0.1.1-beta.2-x64.msi`
- **便携版**：`Micasa-0.1.1-beta.2-portable-x64.zip`

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

## 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者。
- 360° 全景默认 4096 长边纹理；8K 源图会降采样，暂不分块。
- RAW 只显示内嵌 JPEG 预览；没有预览的 RAW 会提示，不做完整解码。
- 超大 CMYK TIFF 首次 fit 解码仍可能需要几秒（WIC 全图转换）；100% 视口裁剪和旋转很快。

---

# Micasa 0.1.1 beta.2 (English)

A beta that rounds out the viewing experience.

## New

- **Interaction fixes:** the panorama centre shifts with the details panel; hold navigation advances at the decoder’s pace; the 360° / RAW preview badges hide with the controls; any crop, refine or 100% large-image load reuses the loading animation; background modes include Black and apply consistently in window and fullscreen.
- **360° panorama:** 2:1 equirectangular images enter the sphere automatically in window or fullscreen; drag to look around, wheel to change FOV, `0` to reset, `P` / `Esc` to exit, with a 360° badge in the top-right and double-click toggling 75° / 35° FOV. The panorama texture is decoded separately at 4096 long side.
- **Common RAW previews:** CR2 / CR3 / NEF / NRW / ARW / SR2 / SRF / RAF / DNG / ORF / RW2 / RWL / PEF / SRW show the embedded JPEG preview only; no full RAW decoding. RAW files are not tracked in folders by default; enable “RAW preview” in Settings.
- **No rotation for RAW previews:** rotate buttons are hidden for RAW to avoid writing into the container.
- **Hold arrow keys to accelerate:** the first press switches immediately, then speed ramps up and peaks around 2 seconds; the transition shortens and becomes instantaneous. Release, focus loss, menus or folder edges stop it.
- **Up / Down zoom:** 1.1× per step, anchored at the viewport centre.
- **Circular magnifier:** hold `Shift` to show and release to hide; click the image to place it. Mouse movement no longer triggers re-decoding. The loupe has a circular clip, border and crosshair; wheel switches 2× / 4× / 8×, with the current image region shown while the high-resolution crop loads.
- **Background modes:** Acrylic (default) / Mica / Mica Alt / tinted acrylic / blurred current image / Black. Window and fullscreen share the same background; tinted acrylic offers Auto, Blue, Purple, Green, Orange and Pink; image blur follows the current image, gets three box-blur passes, is darkened, and is scaled proportionally instead of stretched; Mica / Mica Alt keep a translucent desktop base. Mica falls back to Acrylic on Windows 10.
- **Print moved into the capsule:** the menu is Settings / Keyboard shortcuts / Language / About again; `Ctrl+P` remains.
- **Keyboard shortcut help:** open it from the three-dot menu or `F1`.
- **Hidden `Ctrl+I`:** inverts the current image; press again to restore; switching images resets it.
- **Filmstrip thumbnail improvements:** embedded thumbnails are used first; requests spread from the current item; scrolling no longer queues stale work. A cold 12-image folder fills in under 0.4 s.
- **Folder cache and first frame:** large folders show the current image first and scan in the background; reopening hits the local list cache. A 2951-file folder scans in about 10–35 ms.

**Install:** `Micasa-0.1.1-beta.2-x64.msi` or `Micasa-0.1.1-beta.2-portable-x64.zip`.

**Known limitations:** unsigned installer/exe; 360° panorama uses a 4096-long-side texture and downsamples 8K sources (no tiling yet); RAW shows the embedded JPEG preview only; very large CMYK TIFFs may still take a few seconds on first fit decode, while 100% crop and rotation are fast.
