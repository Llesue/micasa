# Micasa 0.1.0

首个公开版本。

![Micasa 0.1.0](https://github.com/Llesue/micasa/releases/download/v0.1.0/screenshot.jpg)

## 特点

- 一个 exe，约 1 MB；无第三方 DLL、无运行时依赖，静态 CRT
- 全屏、无工具栏；悬浮胶囊 + 底部缩略图条，空闲自动隐藏
- 原生 Win32 + Direct2D + Direct3D 11 + DirectComposition；GPU 绘制、缩放和过渡
- 打开先出预览帧，再解码当前显示尺寸；大图不需要先解整张原图
- base + 视口 crop：100 MP JPEG 在 fit 下约 90–100 MB，100% 约 130–150 MB
- 以光标为锚点缩放；双击 / 滚轮 / 键盘都围绕锚点；大图小图都能自由拖动，不强制回中
- JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF（取决于系统解码器）
- CMYK + ICC 走 Little CMS；EXIF 方向自动应用
- GIF / APNG 动画；失焦暂停、遵循循环次数、缩放不重置
- 多页 TIFF；SVG / SVGZ 内置轻量矢量渲染
- 详情面板：RGB 直方图、文件信息、相机/镜头/曝光参数，GPS 默认隐藏
- 中英双语；单实例；系统文件选择器；拖放打开
- 完全本地，无云、无遥测；MIT 开源

## 安装

- **MSI**：`Micasa-0.1.0-x64.msi`，默认安装到 `C:\Program Files\Micasa`，可选桌面快捷方式、图片打开方式、HEIC / AVIF 打开方式
- **便携版**：`Micasa-0.1.0-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式，设置写在 exe 旁边

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

## 格式

支持 JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF。

不支持：RAW、视频、PSD / AI / EPS / PDF、动画 WebP 播放、完整 SVG/CSS、HDR/10-bit 输出。大 PNG/TIFF/动画受 WIC 和内存限制；超大 JPEG 受熵解码时间限制。

## 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者
- Windows 10/11 x64
- WebP / HEIC / AVIF 需要 Microsoft Store 解码器
- 安装向导为英文；应用内支持中英双语

---

# Micasa 0.1.0 (English)

First public release.

- One ~1 MB exe; no third-party DLLs, no runtime, static CRT
- Full screen, no toolbar; floating capsule and bottom filmstrip, auto-hide when idle
- Native Win32 + Direct2D + Direct3D 11 + DirectComposition; GPU drawing, scaling and transitions
- Preview frame first, then decode at display size; no full-resolution decode for huge images
- Base + viewport crop: about 90–100 MB at fit and 130–150 MB at 100% for a 100 MP JPEG
- Cursor-anchored zoom; double-click, wheel and keyboard all zoom around the anchor; free dragging for large and small images, no forced recentring
- JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF (depends on system codecs)
- CMYK + ICC through Little CMS; EXIF orientation applied
- GIF / APNG animation; pauses when unfocused, honours loop counts, keeps playing after zoom
- Multi-page TIFF; built-in lightweight SVG / SVGZ rendering
- Details panel: RGB histogram, file info, camera/lens/exposure metadata, GPS hidden by default
- Chinese / English UI; single instance; system file dialog; drag and drop
- Fully local, no cloud, no telemetry; MIT licensed

**Install:** `Micasa-0.1.0-x64.msi` (installs to `C:\Program Files\Micasa`, optional shortcuts and file associations) or `Micasa-0.1.0-portable-x64.zip` (empty `micasa.ini` enables portable mode).

**Not supported:** RAW, video, PSD / AI / EPS / PDF, animated WebP playback, full SVG/CSS, HDR/10-bit output. Very large PNG/TIFF/animations are limited by WIC and memory; very large JPEGs by entropy-decoding time.

**Known limitations:** unsigned installer/exe (SmartScreen may warn); Windows 10/11 x64; WebP / HEIC / AVIF require Microsoft Store codecs; installer wizard is English, the app UI is bilingual.
