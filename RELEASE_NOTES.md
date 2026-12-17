# Micasa 0.1.7

对比上一个正式版 0.1.6 的修复。

## fix

- 修复快速按方向键切换图片（尤其是长按连翻）时，右侧详情面板一整段时间不显示 EXIF/文件信息的问题。现在每张新图真正上屏后都会立即异步加载详情，不再在长按连翻期间暂停或延迟；后台线程会合并积压请求只处理最新一张，旧请求的结果按 `(路径, generation, 尺寸)` 校验后直接丢弃，切到新图时先清空旧详情，因此连翻过程中详情保持可见且不会串图。
- 不影响长按连翻的既有行为：第一下保留正常过渡，第二张起硬切、跳过预览并等待主帧，详情加载不会阻塞图片切换。

## 安装

- **MSI**：`Micasa-0.1.7-x64.msi`，默认安装到 `C:\Program Files\Micasa`。
- **便携版**：`Micasa-0.1.7-portable-x64.zip`，解压到可写目录；空 `micasa.ini` 启用便携模式。

Windows 10/11 不允许安装包静默修改默认程序，安装后请在“默认应用”中选择 Micasa。

---

# Micasa 0.1.7 (English)

Fixes since the previous stable release, 0.1.6.

## fix

- Fixed the details panel staying blank without EXIF/file information while rapidly switching images with the arrow keys (especially during long-press navigation). Each newly displayed image now requests its details immediately, including during nav-hold; the background worker coalesces queued requests to the latest one, stale results are dropped by `(path, generation, dimensions)` validation, and old details are cleared when a new image appears, so details remain visible during rapid navigation and can never show another image's metadata.
- Preserved the existing long-press navigation invariants: the first arrow keeps the normal transition, the second image onward hard-cuts, skips previews and waits for the main frame; details loading never blocks navigation.

## Installation

- **MSI:** `Micasa-0.1.7-x64.msi`, installed to `C:\Program Files\Micasa` by default.
- **Portable:** `Micasa-0.1.7-portable-x64.zip`; extract to a writable folder. An empty `micasa.ini` enables portable mode.

Windows 10/11 does not allow the installer to change default apps silently; choose Micasa under Default Apps after installation.
