# Micasa 0.1.5

对比上一个正式版 0.1.4 的更新。本版重做了背景系统，加入独立设置窗口、置顶与窄窗口适配，并恢复了图片模糊背景。

## feat

- **背景模式重做**：保留亚克力、毛玻璃、图片模糊、纯色四种背景；窗口和全屏共用同一套效果与调色参数。
  - **亚克力**：Win11 22H2+ 使用 Windows.UI.Composition 实时桌面模糊并叠加细颗粒噪点，颜色、不透明度、噪点、模糊强度均可调，默认黑色 70%、噪点 20%、模糊 50%；失焦后继续保持实时模糊；高对比度、省电模式或关闭系统透明效果时回退所选颜色的纯色。Win10 1809+ / Win11 21H2 使用经典系统亚克力（模糊强度由系统固定，设置里隐藏模糊滑块；颜色、不透明度和噪点由应用层叠加）。更老的系统或系统接口不可用时自动回退毛玻璃。
  - **毛玻璃**：全自绘桌面截图模糊，颜色、不透明度、模糊强度可调（默认黑色 70%、模糊 30%）；平时隐藏，按 `F2` 可显示调试选项；亚克力不可用时设置里直接显示「毛玻璃 / 图片模糊 / 纯色」并自动回退毛玻璃，此时 `F2` 不再响应。虚拟桌面底图按 1/8 保存，刷新时避让窗口所在矩形，不截到自身也不闪窗；拖动/缩放时背景 200ms 渐入纯黑，放下刷新后再 200ms 渐出。
  - **图片模糊**：恢复当前图片模糊背景，只有一条模糊度滑块（默认 50%，最低档相当于旧版 15% 强度），固定压暗；窗口和全屏跟随当前图片，翻页或旋转后重新生成底图。
  - **纯色**：暗色预设整体提亮一档，支持自定义 HSV 取色；不透明度默认 70%，半透明时直接透出桌面。
- **独立设置窗口**：设置改为可拖动的小窗口，可以拖到看图器窗口外，不再压暗主窗口；修改立即生效；背景选项和调节项按当前系统实际可用的背景模式呈现。配置升级到 v19，旧配置自动迁移。
- **总是置顶与临时置顶**：设置新增「总是置顶」开关（默认关闭）。窗口模式胶囊里、打印按钮前新增置顶按钮：未开启时点击临时置顶，已开启时点击临时取消置顶，再点恢复，不写入设置；全屏始终置顶；设置窗口跟随主窗口的置顶状态。
- **窄窗口适配**：窗口宽度低于 560 DIP 时隐藏胶囊里的详情按钮和详情面板，图片区占满宽度；低于 440 DIP 时隐藏底部缩略图条；拉宽后自动恢复（按 DPI 换算，不按物理像素硬编码）。
- **扩展提示优化**：已安装且可解码的 WebP / HEIC / AVIF 格式不再显示 info 提示图标（HEIC 需 HEIF + HEVC 均可用）；检测只在打开或聚焦设置时进行，不阻塞打开图片。
- **界面默认值**：背景预设色提亮一档；默认亚克力颜色/不透明度 70%、噪点 20%、模糊 50%，毛玻璃不透明度 70%、模糊 30%，纯色不透明度 70%。

## fix

- 修复从菜单打开独立设置窗口后，主程序关闭按钮等需要点击两次才生效的问题（鼠标抬起发给新窗口导致残留吞点击、标题拖动和鼠标捕获状态）。
- 修复设置里的滑块命中区过窄，点圆点上下半部或轨道附近容易没反应的问题；命中区扩大到覆盖圆点和整行高度。
- 修复毛玻璃抓屏可能截到自身或切换抓屏方式时闪一帧的问题。
- 修复毛玻璃快速拖放时的新旧背景硬切闪动。
- 修复工具栏自动隐藏时鼠标光标一起消失的问题。
- 修正置顶按钮图标方向。

## 安装

- **MSI**：`Micasa-0.1.5-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-0.1.5-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序；安装后请在“默认应用”中选择 Micasa。

---

# Micasa 0.1.5 (English)

Changes since the previous stable release, 0.1.4. This release reworks the background system, adds a separate settings window, always-on-top and narrow-window adaptation, and restores the Image blur background.

## feat

- **Reworked background modes:** Acrylic, Glass, Image blur and Solid share the same effects and colour controls in windowed and fullscreen mode.
  - **Acrylic:** on Windows 11 22H2+ uses a Windows.UI.Composition backdrop blur for live desktop blurring with a fine noise layer; colour, opacity, noise and blur strength are adjustable, defaulting to black at 70%, noise 20%, blur 50%. Blur stays live when unfocused; falls back to an opaque version of the chosen colour under high contrast, battery saver, or when system transparency is disabled. Windows 10 1809+ / Windows 11 21H2 use the classic system acrylic (blur radius is fixed by the system, so the blur slider is hidden; colour, opacity and noise are overlaid by the app). Older systems or unavailable system APIs fall back to Glass automatically.
  - **Glass:** fully self-drawn desktop screenshot blur with adjustable colour, opacity and blur strength (default black 70%, blur 30%); hidden by default and revealed as a debug option with `F2`. When Acrylic is unavailable, settings show Glass / Image blur / Solid directly and fall back to Glass automatically, and `F2` is ignored. A 1/8-scale virtual-desktop buffer avoids the window rectangle on refresh, so it never captures itself and does not flash; dragging or resizing fades to black over 200 ms, refreshes on drop and fades back in over 200 ms.
  - **Image blur:** restores the blurred-current-image backdrop with a single blur-strength slider (default 50%; the minimum matches the previous 15% strength) and fixed darkening; windowed and fullscreen follow the current image and rebuild the backdrop after page changes or rotation.
  - **Solid:** dark presets are one step brighter, with a custom HSV picker; opacity defaults to 70%, and translucency shows the desktop directly.
- **Separate settings window:** settings now open in a draggable window that can move outside the viewer and no longer dims the main window; changes apply immediately; background options and controls reflect the modes actually available on the current system. Config schema upgraded to v19 with automatic migration.
- **Always on top and temporary pin:** added an “Always on top” toggle (off by default). A pin button before the print button in the windowed capsule temporarily pins or unpins the window without writing to settings; fullscreen is always on top; the settings window follows the main window's topmost state.
- **Narrow-window adaptation:** below 560 DIP wide, the details button and panel are hidden and the image uses the full width; below 440 DIP the bottom filmstrip is hidden; both return when widened (scaled by DPI, never hard-coded physical pixels).
- **Extension hint cleanup:** installed and decodable WebP / HEIC / AVIF formats no longer show the info hint icon (HEIC requires both HEIF and HEVC); detection runs only when settings is opened or focused, without blocking image opening.
- **UI defaults:** background presets are brighter; defaults are Acrylic colour/opacity 70%, noise 20%, blur 50%; Glass opacity 70%, blur 30%; Solid opacity 70%.

## fix

- Fixed the main window close button and other clicks sometimes needing two clicks after opening the separate settings window from the menu (a mouse-up delivered to the new window left stale click-swallow, title-drag and capture state behind).
- Fixed settings sliders having a hit area only as tall as the thin track, so clicking the upper/lower half of the knob or near the track could miss; the hit area now covers the knob and full row height.
- Fixed Glass capture potentially capturing itself or flashing a frame when switching capture methods.
- Fixed a hard cut/flash when quickly dragging and dropping with Glass.
- Fixed the mouse cursor disappearing together with the auto-hidden toolbar.
- Fixed the direction of the pin button icon.

## Installation

- **MSI:** `Micasa-0.1.5-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-0.1.5-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
