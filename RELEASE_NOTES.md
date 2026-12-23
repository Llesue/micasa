# Micasa 1.0.1

对比上一个正式版 1.0.0 的修复。

## fix

- 修复 Windows 10 上背景显示为不透明灰色“亚克力”、没有自动切换毛玻璃的问题。Win10 不再启用无法正常透明生效的 WCA 经典亚克力，自动回退为自绘毛玻璃；Win11 22H2+ 的 WUC 亚克力保持不变。

## 安装

- **MSI**：`Micasa-1.0.1-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-1.0.1-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序，安装后请在“默认应用”中选择 Micasa。

---

# Micasa 1.0.1 (English)

Fixes since the previous stable release, 1.0.0.

## fix

- Fixed the background appearing as opaque grey "acrylic" on Windows 10 without falling back to Glass. Windows 10 no longer enables the WCA classic acrylic path that cannot render transparently and falls back to self-drawn Glass automatically; the WUC acrylic path on Windows 11 22H2+ is unchanged.

## Installation

- **MSI:** `Micasa-1.0.1-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-1.0.1-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
