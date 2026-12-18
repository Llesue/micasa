# Micasa 1.0.0

对比上一个正式版 0.1.7 的更新。

Micasa 已完成预期目标，从本版本起退出频繁更新模式。后续更新会在完成更完善的测试后再发布，放慢更新节奏；同时也欢迎随时提交 issue 和建议。

## fix

- 修复首次打开时底部导航条缩略图为空的问题：缩略图线程创建时正确同步当前 generation；导航条隐藏时仍不提前请求缩略图，鼠标拉起导航条后立即开始加载并显示缩略图。

## 安装

- **MSI**：`Micasa-1.0.0-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-1.0.0-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序，安装后请在“默认应用”中选择 Micasa。

---

# Micasa 1.0.0 (English)

Changes since the previous stable release, 0.1.7.

Micasa has reached its intended goals. Starting with this release, it exits frequent-update mode: future updates will be released after more thorough testing with a slower cadence. Issues and suggestions are always welcome.

## fix

- Fixed the bottom navigation bar showing empty thumbnails on first open: the thumbnail worker now initializes with the current generation. Thumbnails are still not requested while the bar is hidden; moving the mouse to reveal the bar starts loading them immediately.

## Installation

- **MSI:** `Micasa-1.0.0-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-1.0.0-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
