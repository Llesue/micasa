# Micasa 0.1.4

对比上一个正式版 0.1.3 的更新。应某知乎用户要求，增加窗口大小与位置记忆选项，默认开启。

## feat

- **记忆窗口大小和位置（默认开启）**：窗口模式下自动记住普通窗口的大小、位置和最大化状态，下次以窗口模式启动时恢复。
- **退出全屏回到记忆状态**：从全屏切回窗口时优先恢复记忆的窗口；记忆窗口不在任何显示器工作区内时，自动回退到默认居中窗口。
- 窗口移动、缩放、最大化/还原以及关闭前都会更新记忆；设置里可以随时关闭。关闭后不再跨启动保存/恢复，但本次会话内从全屏切回窗口仍按原行为恢复。
- 记忆写入现有 INI：便携版是 exe 旁边的 `micasa.ini`，安装版是 `%APPDATA%\Micasa\settings.ini`；新增键 `remember_window`、`window_saved`、`window_show`、`window_left/top/right/bottom`。

## fix

- 无。

## 安装

- **MSI**：`Micasa-0.1.4-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-0.1.4-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

---

# Micasa 0.1.4 (English)

Changes since the previous stable release, 0.1.3. Window size and position memory was added at the request of a Zhihu user; it is enabled by default.

## feat

- **Remember window size and position (on by default):** in windowed mode, remember the normal window size, position and maximized state, and restore them the next time the app starts windowed.
- **Leaving fullscreen restores the remembered window:** when switching back from fullscreen, the remembered window is restored first. If it is no longer on any connected display, fall back to a centred default window.
- Window moves, resizes, maximize/restore and close all update the memory. The setting can be turned off at any time; when off, nothing is saved or restored across launches, while switching back from fullscreen within the same session keeps the previous behaviour.
- Memory is stored in the existing INI: `micasa.ini` next to the exe in portable mode, or `%APPDATA%\Micasa\settings.ini` for the installed build. New keys: `remember_window`, `window_saved`, `window_show`, `window_left/top/right/bottom`.

## fix

- None.

## Installation

- **MSI:** `Micasa-0.1.4-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-0.1.4-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
