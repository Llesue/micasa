# Micasa 0.1.1

一次以“打开更快、颜色更准、操作更顺手”为主的更新。

![Micasa](https://github.com/Llesue/micasa/releases/download/v0.1.1/screenshot.jpg)

## 本次更新

- **目录里图片很多时，打开图片不再慢**：目录枚举不再逐文件查询属性；首帧只解码当前图片，文件夹列表在后台扫描。同一文件夹再次打开会命中本地列表缓存。
- **CR2 预览**：Canon CR2 直接显示相机内嵌的 JPEG 预览，颜色正常，不做 RAW 解码、不去马赛克。没有可用预览时会明确提示。
- **CMYK TIFF 不再发黑**：按 WIC 实际输出的像素格式处理，CMYK TIFF 在 fit / 100% 下颜色正常。
- **CMYK 大图 100% 视口裁剪**：100% 时按视口解码真实像素，不再把 1/8 base 放大。
- **旋转更顺手**：只改 EXIF 方向；已解码的图片在内存里直接旋转，大图不用等重新解码；旋转后视角自动映射；不支持旋转时按钮会隐藏。
- **最大缩放**：从 8×fit / 100% 提升到 8×fit / 150%。
- **打印**：Ctrl+P 或三点菜单，单图 / 当前页；系统打印对话框，A4 / Letter / Microsoft Print to PDF，等比居中。
- **加载指示器**：胶囊隐藏时平滑移到右上角，出现时回到胶囊左侧。
- **详情面板**：没有 EXIF 时不再显示空的“拍摄”段，也不再显示“未知 / 未定义”行。
- **切换动画**：翻页过渡改为先快后慢的 ease-out。

## 安装

- **MSI**：`Micasa-0.1.1-x64.msi`，默认安装到 `C:\Program Files\Micasa`，可选桌面快捷方式、图片打开方式、HEIC / AVIF / CR2 打开方式
- **便携版**：`Micasa-0.1.1-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式，设置和目录缓存写在 exe 旁边

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

## 格式

支持 JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF，以及 Canon CR2 的内嵌 JPEG 预览。

不支持：完整 RAW 解码、视频、PSD / AI / EPS / PDF、动画 WebP 播放、完整 SVG/CSS、HDR/10-bit 输出。大 PNG/TIFF/动画受 WIC 和内存限制；超大 JPEG 受熵解码时间限制。

## 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者
- Windows 10/11 x64
- WebP / HEIC / AVIF 需要 Microsoft Store 解码器
- CR2 只显示内嵌预览；100% 看到的是预览图片本身的分辨率
- 安装向导为英文；应用内支持中英双语

---

# Micasa 0.1.1 (English)

A release focused on faster opening, accurate colours and smoother controls.

## What's new

- **Large folders no longer slow down opening an image.** Folder enumeration no longer stats every file; the first frame decodes only the current image while the folder list is scanned in the background. Reopening the same folder uses a local list cache.
- **CR2 preview.** Canon CR2 files show the camera's embedded JPEG preview with correct colours; no RAW decoding or demosaicing. A clear message appears when no preview is available.
- **CMYK TIFF no longer renders black.** The actual WIC output pixel format is used, so CMYK TIFFs look correct at fit and 100%.
- **100% crop for large CMYK images.** At 100%, only the visible area is decoded at real pixel density instead of upscaling the 1/8 base.
- **Better rotation.** Only EXIF orientation is written; the decoded image rotates in memory, so huge files do not wait for a re-decode. The view is mapped to the new orientation, and rotate buttons hide when unsupported.
- **Maximum zoom** raised from 8×fit / 100% to 8×fit / 150%.
- **Printing.** Ctrl+P or the three-dot menu, single image / current page, system print dialog, A4 / Letter / Microsoft Print to PDF, aspect-fit and centred.
- **Loading indicator** slides to the top-right corner while the capsule is hidden and returns when it reappears.
- **Details panel** no longer shows an empty camera section or “unknown / undefined” rows when a file has no EXIF.
- **Ease-out page transition** instead of a linear one.

**Install:** `Micasa-0.1.1-x64.msi` (installs to `C:\Program Files\Micasa`, optional shortcuts and file associations for images, HEIC/AVIF and CR2) or `Micasa-0.1.1-portable-x64.zip` (empty `micasa.ini` enables portable mode; settings and folder cache live next to the exe).

**Formats:** JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF, plus the embedded JPEG preview in Canon CR2.

**Not supported:** full RAW decoding, video, PSD / AI / EPS / PDF, animated WebP playback, full SVG/CSS, HDR/10-bit output. Very large PNG/TIFF/animations are limited by WIC and memory; very large JPEGs by entropy-decoding time.

**Known limitations:** unsigned installer/exe (SmartScreen may warn); Windows 10/11 x64; WebP / HEIC / AVIF require Microsoft Store codecs; CR2 shows the embedded preview only, so 100% is limited to the preview resolution; the installer wizard is English while the app UI is bilingual.
