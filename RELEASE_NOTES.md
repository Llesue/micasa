# Micasa 0.1.7

对比上一个正式版 0.1.6 的更新。

## fix

- 修复快速按方向键切换图片（包括连续轻点和长按连翻）时，右侧详情面板只剩直方图、文件信息和 EXIF 空白的问题。现在切图时会提前异步加载并在内存中缓存详情，切换瞬间立即显示当前图片的文件信息，缓存命中或加载完成后立即显示完整 EXIF；邻居图片会预取详情，过期结果只进入缓存并经过严格校验后才显示，不会串图。长按连翻的过渡、硬切、跳过预览和等待主帧行为保持不变。
- 修复中文输入法开启时按 `i` 等快捷键会被输入法拦截、需要先切英文的问题。Micasa 窗口内不再启用 IME/TSF 文本输入，快捷键直接生效，不影响其他程序的输入法状态。

## 安装

- **MSI**：`Micasa-0.1.7-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-0.1.7-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序，安装后请在“默认应用”中选择 Micasa。

---

# Micasa 0.1.7 (English)

Changes since the previous stable release, 0.1.6.

## fix

- Fixed the details panel showing only the histogram while rapidly switching images with the arrow keys (both rapid taps and long-press navigation): file information and EXIF are now loaded ahead asynchronously and cached in memory. The current image's file information appears immediately on each frame, with full EXIF shown as soon as cached/loaded; neighbour details are prefetched, stale results are only cached and validated before display so another image's metadata can never appear. Long-press transition, hard-cut, preview skipping and main-frame waiting behavior are unchanged.
- Fixed `i` and other shortcuts being intercepted by the Chinese IME, which previously required switching to English first. IME/TSF text input is now disabled inside Micasa windows so shortcuts work directly, without changing the input method state of other applications.

## Installation

- **MSI:** `Micasa-0.1.7-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-0.1.7-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
