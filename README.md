<p align="center">
  <img src="assets/micasa-logo.svg" alt="Micasa" width="420">
</p>

# Micasa image viewer

> 轻量、原生、全屏无工具栏的图片查看器。

[English](README.en.md) · 简体中文

## 为什么做 Micasa

我用了很多年 Picasa Photo Viewer 的提取版：双击图片，看到图，关掉。几乎没有界面负担。这个体验我一直很喜欢。

但 Picasa 太老了：CMYK 偏色、超大图打开慢、放大后细节跟不上，没有 SVG / APNG / HEIC / AVIF，高 DPI 和多显示器下也有不少小毛病。后来也试过一些 Picasa-like 的开源看图软件，但大多体积偏大、启动意外地慢，功能列表很长，真正用到的却没几个。

我想要的东西其实很简单：全屏、无工具栏、打开就看、缩放跟手、现代格式、颜色正确、一个 exe。于是有了 Micasa。

名字来自西班牙语 **mi casa**（我的家）。照片应该待在自己的文件夹里，而不是被导入到某个云端账户里。

### 和常见同类软件的定位差异

下表只比较定位和关键能力，不是完整规格表；体积和功能会随版本、插件和系统扩展变化，具体以各项目官方说明为准。

**基础信息**

| 软件 | 定位 | 体积量级 | 便携 | 开源 |
|---|---|---|---|---|
| **Micasa** | 极简全屏、打开就看 | 约 1.2 MB | 是 | 是（MIT） |
| Picasa Photo Viewer | 直接对标：极简看图（已停止更新） | 小（提取版） | 提取版 | 否 |
| void Image Viewer | Everything 作者出品，轻量快速 | 约 0.4 MB | 是 | 是（MIT） |
| ImageGlass | 现代通用看图工具 | 几十 MB | 是 | 是（GPL） |
| IrfanView | 经典工具型看图 | 几 MB + 插件 | 是 | 否 |
| XnView MP | 格式覆盖很全 | 几十 MB | 是 | 否 |
| 2345 看图王 | 国内功能型看图 / 图片管理 | 约 15–20 MB | 否 | 否 |
| JPEGView | 极简小工具 | 约 1 MB | 是 | 是（GPL） |
| Windows 照片 | 系统默认查看器 | 系统内置 | 否 | 否 |

**格式与特色**

| 软件 | 现代格式 | RAW | 360° 全景 | 超大图 tile 缓存 |
|---|---|---|---|---|
| **Micasa** | WIC（需扩展） | 仅内嵌预览 | 有 | 有 |
| Picasa Photo Viewer | 旧格式 | 有限 | — | — |
| void Image Viewer | WebP / GIF | — | — | — |
| ImageGlass | WIC / 插件 | 插件 / 扩展 | — | — |
| IrfanView | 插件 | 插件 | — | — |
| XnView MP | 内置 / 插件 | 完整 | — | — |
| 2345 看图王 | 内置（含 RAW / PSD） | 支持 | — | — |
| JPEGView | 基础格式 | — | — | — |
| Windows 照片 | 系统扩展 | 有限 | — | — |

> “—”表示没有同等能力或不是该软件的主打方向。
> “WIC（需扩展）”表示使用 Windows 自带或 Microsoft Store 解码器，不是 Micasa 内置。JPEG / PNG / GIF / APNG / TIFF / BMP 等使用系统自带能力；WebP / HEIC / AVIF 需要安装对应扩展，未安装时 Micasa 会提示并给出商店入口。
> Picasa Photo Viewer 已于 2016 年停止更新；这里比较的是可独立运行的提取版。
> void Image Viewer 这里指 voidtools 原版；社区 fork 额外带 LibRaw RAW 支持，和原版不是同一个构建。
> 2345 看图王为国内发行版，安装器可能包含推广 / 捆绑选项，安装时留意；格式与功能以官方说明为准。

Micasa 基本沿用了 Picasa Photo Viewer 的“双击就看、几乎没有界面”的思路，同时补上现代格式、CMYK/ICC 颜色、全景和大图 tile 缓存。

Micasa 的重点不是覆盖所有专业格式，而是：**一个 exe、无运行时、打开快、CMYK 颜色正确，并给大图做 tile 缓存和全景浏览**。需要完整 RAW 编辑、图库管理或视频播放时，其他工具更合适。

![Micasa 截图：全屏查看 CMYK 图片，右侧详情面板](assets/screenshot.jpg)

## 特点

- **一个 exe，约 1 MB**：无第三方 DLL、无运行时依赖；静态 CRT，不需要安装 Visual C++ 运行库
- **全屏、无工具栏**：只保留悬浮胶囊和底部缩略图条，鼠标不动时自动隐去
- **打开就看**：先出预览帧，再解码当前显示尺寸；大图不用等整张原图
- **目录再大也不拖累首屏**：目录列表缓存在本地，首帧只解码当前图；文件多时后台扫描，底片条和左右键后补
- **加载反馈**：主图、任意倍率 crop、refine、旋转和 100% 大图加载都显示加载动画；150ms 内完成不闪烁
- **现代格式**：JPEG / PNG / APNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / HEIC / AVIF（取决于系统解码器）
- **RAW 预览**：CR2 / CR3 / NEF / ARW / RAF / DNG / ORF / RW2 / PEF 等直接显示相机内嵌的 JPEG 预览，不做 RAW 解码、不去马赛克；默认不在目录里跟踪，可在设置里打开
- **360° 全景**：2:1 equirectangular 图自动进入全景模式，窗口/全屏都支持；进入后按文件名 hash 缓慢自动环视，拖动、点击或滚轮才停止；鼠标拖动转向，滚轮调 FOV，按 `P` 或菜单退出，右上角显示 360°；双击在 75° 与 35° FOV 之间切换
- **颜色正确**：CMYK 走 Little CMS，应用 ICC；TIFF 的 CMYK 不再被误当成 BGRA 发黑；EXIF 方向自动转正
- **大图内存可控**：base + 视口裁剪，100 MP JPEG 在 fit 下约 90–100 MB，100% 约 130–150 MB（取决于屏幕尺寸）
- **缩放跟手**：滚轮/键盘围绕锚点缩放；双击放大到 100% 时围绕光标，返回 fit/base 时平滑回中，不再先缩小再跳中心；小图和大图都能自由拖动，不强制回中；最大 8×fit / 150%
- **旋转**：只改 EXIF 方向；已解码的图在内存里转，大图不用等重新解码；不支持旋转时按钮会自动隐藏
- **打印**：Ctrl+P 或胶囊里的打印按钮，单图/当前页；系统打印对话框，A4/Letter/PDF，等比居中
- **临时置顶**：窗口模式胶囊里打印按钮前有置顶按钮；未开启“总是置顶”时点击临时置顶，已开启时点击临时取消，再点恢复，不写入设置；全屏始终置顶
- **窄窗口自适应**：窗口宽度低于 560 DIP 时隐藏胶囊里的详情按钮和详情面板，低于 440 DIP 时隐藏底部缩略图条；拉宽后自动恢复（按 DPI 换算）
- **圆形放大镜**：按住 `Shift` 只显示准星；点击图片钉住并在旁边显示 100% 放大图；圆圈标出实际采样区域；按住 Shift 连续点击可重新钉住，松开 Shift 后下一次点击/拖动收起；固定一档，滚轮不改倍率
- **背景模式**：亚克力 / 毛玻璃 / 纯色，默认亚克力；窗口和全屏使用同一套效果
  - **亚克力**：Win11 22H2+ 通过 Windows.UI.Composition 的 backdrop blur 做实时桌面模糊，并叠加细颗粒噪点；颜色和不透明度控制染色层的颜色与覆盖程度（也就是亮度），默认黑色 80%；噪点强度和模糊强度可调，默认 50%；失焦后继续保持模糊并实时更新，不再退化成灰色或纯黑；高对比度、省电模式或关闭系统透明效果时回退所选颜色的纯色。Win10 禁用并自动回退毛玻璃
  - **毛玻璃**：全自绘桌面截图模糊，模糊强度可调（默认 50%）；平时在设置里隐藏，作为亚克力不可用（如 Win10）时的自动回退方案；按 `F2` 可临时在背景选项里显示出来用于调试。拖动/缩放窗口时背景 200ms 渐入纯黑，放下后先从虚拟桌面底图更新窗口外区域，再裁出窗口背后的画面并 200ms 渐出；不截到自己也不闪窗；颜色和颜色层不透明度默认黑色 80%
  - **纯色**：默认黑色，内置暗色预设（黑 / 深灰 / 深蓝 / 墨绿 / 深紫 / 深棕）和自定义 HSV 取色；不透明度默认 80%，半透明时直接透出桌面
- **GIF / APNG / 动画 WebP**：自动播放，失焦/最小化暂停，循环次数遵循文件；缩放后不重置动画
- **超大图 tile 缓存**：progressive JPEG / 超大 TIFF / 静态 PNG 首次 100% 全解后切 1024px tile；后续局部浏览只读附近块，第二次打开 fit 直接读缓存 base；带 alpha 的 PNG / RGBA TIFF 用无损 PNG tile 保留透明通道。缓存切块最多 4 线程并行，当前图 tile 在内存里做 64MB LRU；缓存按源文件失效，7 天未用或超过 2GB 自动清理；`settings.ini` 会按实测耗时学习 `cache_ms_mp_*` 和 `cache_trigger_ms`，自动决定多大的图值得缓存
- **详情面板**：左侧标签、右侧值两列；显示名称、路径、创建时间；长文件名/路径自动换行；直方图 2:1，标题层级更清楚
- **多页 TIFF**：左右键在文件内部翻页
- **SVG / SVGZ**：内置轻量矢量渲染，支持 path / rect / circle / ellipse / line / polyline / polygon、viewBox、transform、透明度和简单 CSS
- **单实例**：再次打开图片会复用已有窗口
- **中英双语**、**绿色便携模式**、**完全本地**、**MIT 开源**

## 安装

### 方式一：MSI 安装包（推荐）

下载 `Micasa-0.1.4-x64.msi`，双击安装。默认安装到 `C:\Program Files\Micasa`，创建开始菜单快捷方式。

安装向导里可以选：

- **桌面快捷方式**：默认不创建
- **图片打开方式**：把 Micasa 注册到“打开方式”和 Windows“默认应用”，默认开启
- **HEIC / AVIF 打开方式**：默认关闭；需要系统已安装 HEIF / HEVC / AV1 解码器
- **CR2 打开方式**：默认关闭；只关联 CR2 内嵌预览，不做完整 RAW 解码

安装后，Windows 10/11 **不会**允许安装包静默修改默认程序。请在 **设置 → 应用 → 默认应用** 中把 Micasa 设为默认；安装完成页也有提示。

卸载：**设置 → 应用 → 已安装的应用 → Micasa**，或使用开始菜单里的卸载入口。卸载不会删除 `%APPDATA%\micasa\settings.ini`。

> 安装包和 exe 目前未签名，Windows SmartScreen 可能提示“未知发布者”。可以点“更多信息 → 仍要运行”，或用 `SHA256SUMS.txt` 校验下载文件。

### 方式二：便携版

下载 `Micasa-0.1.4-portable-x64.zip`，解压到一个**可写**的文件夹（不要放在 `Program Files` 里）。

压缩包里的 `micasa.ini` 是一个**空文件**。Micasa 启动时如果发现 exe 旁边有这个文件，就会进入便携模式：所有设置写到这个 `micasa.ini`，不写 `%APPDATA%`。把这个 ini 留在 exe 旁边就是真正的绿色版；删掉它就会回到 `%APPDATA%\micasa\settings.ini`。

便携版不写注册表、不注册文件关联。想用右键“打开方式”：

1. 右键图片 → **打开方式** → **选择其他应用**
2. 点 **更多应用** → **在这台电脑上查找其他应用**
3. 选中 `micasa.exe`

第一次需要手动找一次；之后 Micasa 会出现在“打开方式”列表里。也可以直接把图片拖到 `micasa.exe` 或窗口里。

如果希望 Micasa 出现在“默认应用”和“打开方式”列表、并拥有完整的文件关联，请使用 MSI 安装版。

### 系统要求

- Windows 10 / 11，x64
- WebP / HEIC / AVIF 需要对应的 Microsoft Store 解码器；Micasa 不捆绑这些解码器

## 使用

不带参数运行 `micasa.exe` 会弹出系统“打开图片”对话框；取消则退出。

```cmd
micasa.exe "D:\Photos\example.jpg"
```

图片可以直接拖到窗口或 exe 上。

### 快捷键

| 操作 | 行为 |
|---|---|
| 滚轮 | 以光标为锚点缩放（可在设置里改成翻页，Ctrl+滚轮始终缩放） |
| 放大后拖动 | 平移；大图小图都能拖，不强制回中 |
| 双击图片 | 在「智能/适应窗口」基点和 100% 之间切换；回 fit/base 平滑回中 |
| 单击图片 | 显示 / 隐藏悬浮层 |
| 单击图片外围 | 切换窗口 / 全屏 |
| 双击标题条 | 全屏 |
| 拖动标题条 | 移动窗口 |
| ← / → | 上一张 / 下一张；按住加速，第二张起硬切；等当前帧上屏后再继续 |
| ↑ / ↓ | 放大 / 缩小（每次 1.1×，视口中心为锚点） |
| P | 退出 / 重新进入 360° 全景（2:1 图片默认自动进入） |
| Shift（按住） | 显示放大镜准星和采样圈；点击钉住并显示 100% 放大图；连续点击重新钉住；松开 Shift 后点击/拖动收起 |
| R / Shift+R | 顺时针 / 逆时针旋转 90°（写 EXIF 方向；不支持时按钮隐藏） |
| Ctrl+P | 打印当前图片 / 当前页 |
| 0 / 1 | 适应窗口 / 100% |
| I | 打开 / 关闭详情面板 |
| F1 | 打开 / 关闭快捷键帮助 |
| F11 | 窗口 / 全屏 |
| F2 | 调试：显示 / 隐藏毛玻璃背景选项 |
| Esc | 逐层关闭菜单 / 面板，最后退出 |

### 设置

点右上角三个点：**设置 / 快捷键帮助 / 语言（中文 / English）/ 关于**；打印在胶囊按钮里。设置是独立的可拖动小窗口，可以拖到看图器窗口外，不会压暗主窗口；修改立即生效。按 `F2` 可显示/隐藏毛玻璃调试选项。

| 设置 | 选项 |
|---|---|
| 透明图片背景 | 无 / 白色棋盘 / 黑色棋盘 / 纯黑 / 纯白 |
| 图像动画 | 跟随系统 / 开启 / 关闭（适用于 GIF / APNG / 动画 WebP） |
| 背景 | 亚克力 / 纯色；默认亚克力。毛玻璃默认隐藏，按 F2 显示调试选项；Win10 禁用亚克力并自动回退毛玻璃 |
| 颜色（亚克力 / 毛玻璃 / 纯色） | 暗色预设（黑 / 深灰 / 深蓝 / 墨绿 / 深紫 / 深棕）+ 自定义 HSV 取色；默认黑色 |
| 不透明度（亚克力 / 毛玻璃 / 纯色） | 滑块调节，默认 70%；亚克力控制染色层覆盖程度（也就是亮度），毛玻璃控制颜色层覆盖模糊底图，纯色越低越透出桌面 |
| 噪点（亚克力） | 滑块调节，默认 20%；0% 关闭，越高颗粒越明显 |
| 模糊（亚克力 / 毛玻璃） | 滑块调节，亚克力默认 50%、毛玻璃默认 30%；亚克力控制实时模糊半径，毛玻璃控制截图模糊强度，0% 为不模糊 |
| 默认浏览格式 | JPEG / PNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP / RAW 预览；WebP 动画 / HEIC / AVIF 需要系统扩展，RAW 默认关闭。已安装且可用的格式不再显示 `i` 提示图标；HEIC 需 HEIF + HEVC 都可用 |
| 大图缓存 | 自动；`settings.ini` 的 `cache_auto` / `cache_trigger_ms` / `cache_ms_mp_*` 会按实测耗时学习。`cache_trigger_ms=0` 表示满足像素下限就缓存。CPU >65% 或内存不足时推迟建缓存 |
| 工具栏自动隐藏 | 1 秒 / 2.5 秒 / 5 秒 / 从不 |
| 滚轮行为 | 缩放 / 翻页 |
| 首尾循环 | 开 / 关 |
| 总是显示导航栏 | 开 / 关 |
| 详情默认展示 | 启动时打开详情面板 |
| 记忆窗口大小和位置 | 开 / 关；默认开。记住窗口模式的大小、位置和最大化状态，退出全屏时恢复 |
| 总是置顶 | 开 / 关；默认关。主窗口窗口模式始终保持在其它窗口上方；胶囊里的置顶按钮可临时切换 |
| 打开时缩放 | 智能 / 适应窗口 / 100% |

配置保存在 `%APPDATA%\micasa\settings.ini`；便携模式使用 exe 旁边的 `micasa.ini`。

### WebP / HEIC / AVIF

这些格式依赖 Windows Store 的 Microsoft 解码器，Micasa 不捆绑：

- **WebP**：Microsoft Store 搜索 **WebP Image Extension**，或 <https://apps.microsoft.com/detail/9PG2DK419DRG>
- **HEIC**：需要 **HEIF Image Extension**，通常还要 **HEVC Video Extension**
- **AVIF**：需要 **AV1 Video Extension**

缺少解码器时，程序会显示对应提示和 Store 入口。安装后请重启 Micasa。

## 格式支持

### 支持

| 格式 | 说明 |
|---|---|
| JPEG / JPG / JPE / JFIF | 支持 DCT 分级解码，fit 时只解视口附近的小图；CMYK + ICC 走 lcms2 |
| PNG | 通过 WIC；支持常见 8-bit / 16-bit 输入（由 WIC 转换） |
| APNG | 内置解码器；支持 8-bit 灰度 / RGB / 调色板 / RGBA、非隔行；不支持时退回静态 PNG |
| GIF | 支持静态和动画；动画帧会缓存到内存 |
| BMP | 通过 WIC；未压缩，大文件读取和内存开销高 |
| TIFF / TIF | 支持多页 TIFF；CMYK TIFF 走 WIC 实际输出格式，不再整张发黑；100% 视口裁剪支持旋转图 |
| RAW（CR2 / CR3 / NEF / NRW / ARW / SR2 / SRF / RAF / DNG / ORF / RW2 / RWL / PEF / SRW） | 只显示相机内嵌的 JPEG 预览；不做完整 RAW 解码、去马赛克或 RAW 编辑；RAW 预览不提供旋转。没有可用预览时会明确提示。默认不在目录里跟踪 |
| ICO | 支持；像素图标用最近邻整数倍放大 |
| JPEG XR / JXR / WDP / HDP | 取决于系统 WIC 解码器 |
| DDS | 取决于系统 WIC 解码器 |
| SVG / SVGZ | 内置轻量渲染；见下方限制 |
| WebP | 静态通过系统扩展；动画在 WIC 提供多帧时自动播放，帧时长读取 ANMF |
| HEIC / HEIF | 通过系统扩展；需要 HEIF + HEVC |
| AVIF | 通过系统扩展；需要 AV1 |

### 不支持或可能吃力的格式

- **完整 RAW**（所有 RAW 的传感器数据）：**不支持**。只读取相机写入的内嵌 JPEG 预览；接入 LibRaw 会增加体积、依赖和维护面，不符合“一个轻量查看器”的定位。
- **视频**（MP4 / MOV / WebM 等）：不支持。视频解码/播放是另一个产品。
- **PSD / AI / EPS / PDF**：不支持。这些是编辑/文档格式，不是看图格式。
- **SVG 的文本、渐变、滤镜、@media、伪类、var()、完整 CSS 级联**：不支持。内置渲染器只覆盖图标/插画常用子集；完整的 SVG/CSS 引擎会显著增加体积。
- **10-bit / HDR / 广色域输出**：目前输出 sRGB 8-bit；CMYK 会转到 sRGB。D2D/DXGI 的 HDR/广色域管线复杂，0.1.4 不做。
- **BigTIFF、分块 TIFF、部分专业 TIFF**：依赖 WIC，支持范围不保证；不引入 libtiff 是为了保持体积。
- **超大的 PNG / TIFF / BMP**：WIC 通常需要整帧解码，几个 GB 的文件可能很慢甚至内存不足。
- **超大的 GIF / APNG / WebP 动画**：动画帧会全部读入并缓存，几个 GB 的动画基本会爆内存。
- **超大 JPEG**：fit 会走 DCT 1/8 解码，内存通常可控；但压缩码流仍要全部熵解码，1 GB 的 JPEG 可能需要十几秒。DCT 最小只能到 1/8，65535 px 的 JPEG 的 1/8 也有 8192 px，无法再小。
- **多页 TIFF 的 100% 裁剪**：为了按当前页正确处理，会退回整图 base，不申请视口 crop。旋转图的裁剪已支持。

### 为什么有这些取舍

大多数“不做”都是为了**不增加体积和复杂度**：

- 不捆绑 HEIF / AVIF / WebP 解码器，改用 Windows Store 扩展：exe 保持约 1 MB
- 不引入 RAW / 视频 / PDF 解码库：每个都是几 MB 到几十 MB，且会带来新的安全问题；CR2 只读内嵌 JPEG 预览
- 不实现完整 SVG/CSS：一个完整的渲染器会比整个查看器还大
- 不做图库 / 数据库 / 持久化缩略图缓存：目录列表有本地缓存，缩略图只在内存里服务当前目录；大图 tile 缓存是可丢弃的加速数据，不是缩略图库。这是一个查看器，不是 Picasa 的替代品，设置用 INI 就够
- 不做 HDR / 广色域 / 10-bit 输出：先把 sRGB 和 CMYK 做对

## 为什么这么快、这么小

### 技术选型

- **Rust + `windows` crate**：直接调用 Win32，不引入 GUI 框架；release 使用 `opt-level = "z"`、fat LTO、`codegen-units = 1`、`strip`、`panic = "abort"`
- **静态 CRT**：不需要 VC++ 运行库；lcms2 和 flate2 也静态链接
- **D3D11 + DXGI + Direct2D + DirectComposition**：画面绘制、缩放插值、透明度、过渡、文字都在 GPU
- **WIC**：系统图像解码；独立解码线程；先出预览帧，再解 base，放大后按视口解 crop
- **自绘 UI**：没有 HTML/Electron/Qt/.NET；悬浮层、底片条、设置面板都是 D2D 绘制
- **单实例 + 命名互斥体**：再次打开图片只唤醒已有窗口
- **INI 配置**：没有 SQLite、没有数据库、没有后台索引

### 大图优化：base + 视口 crop

传统做法会把整张原图解成 BGRA，100 MP 就是约 400 MB。Micasa 的做法是：

1. **base**：只解到视口大小。JPEG 用 WIC 的 DCT 分级解码（1/8、1/4、1/2）
2. **crop**：放大到 100% 后，只解当前视口 + 约 35% 余量，盖在 base 上
3. **tile 缓存**：超大图第一次 100% 后切 1024px tile；后续只读附近 tile，远距离平移不再重解整张图
4. **释放**：回到 fit 或视口覆盖大部分图像时释放 crop；缓存切完后释放全图暂存
5. **自由平移**：拖动不受边界夹紧；位置由锚点和拖动决定

实测一张 15685×6443 的 JPEG：

```text
fit:  约 90–100 MB（只解 base，不再整图重解码）
100%: 约 130–150 MB（base + 视口 crop，取决于屏幕尺寸）
```

### 渲染细节

- 每显示器 DPI V2；多显示器全屏；窗口位置/大小/最大化状态在切回窗口时恢复；开启“记忆窗口”后跨启动保留
- 背景：亚克力（Win11 22H2+，Windows.UI.Composition 实时模糊 + 噪点，染色层颜色/不透明度默认黑色 80%，失焦保持，高对比度/省电/关闭透明效果时退回所选颜色纯色）/ 毛玻璃（虚拟桌面降到 1/8 作底图，刷新时避让窗口所在矩形再裁剪并做盒式模糊；不依赖 WDA；颜色/不透明度默认黑色 80%，模糊强度默认 50%；快速拖放先完成变黑再换背景）/ 纯色（暗色预设或自定义 + 不透明度默认 80%）
- 透明图片：棋盘格由 GPU bitmap brush 绘制
- 关闭窗口直接 `TerminateProcess`，绕开 D3D/DComp/DLL detach 可能卡住的问题

### 已知限制

- 安装包和 exe 未签名；SmartScreen 可能提示未知发布者
- Windows 10/11 x64；不支持 32 位
- WebP / HEIC / AVIF 依赖系统解码器
- 不支持完整 RAW 解码（只显示内嵌 JPEG 预览）、视频、PSD/AI/PDF、图库管理、图片编辑
- 360° 全景默认按 4096 长边解码纹理；8K 源图会降采样，超大图暂不分块
- SVG 只支持常用子集
- 超大 PNG/TIFF/动画受 WIC / 内存限制；超大 JPEG 受熵解码时间限制
- 安装向导目前是英文（内置 UI 库的默认语言），应用本身支持中英双语

## 构建

需要 Rust stable 和 MSVC 工具链：

```bash
cargo build --release --target x86_64-pc-windows-msvc
```

产物是 `target/x86_64-pc-windows-msvc/release/micasa.exe`。

在 Linux 上交叉编译可以使用 [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin)：

```bash
BUILD_HOST=your-build-host ./scripts/build-remote.sh build --release
```

### 便携版

需要 Python 3（用于生成 ZIP）：

```bash
./scripts/build-portable.sh
```

产物：`dist/Micasa-<version>-portable-x64.zip`，包含 exe、空 `micasa.ini`、README、LICENSE、第三方声明和 release notes。

### MSI

MSI 在 Windows 上用 WiX 3.14 构建：

```powershell
# 安装 WiX 3.14 后，或设置 WIX 环境变量指向 WiX 目录
.\scripts\build-msi.ps1
```

产物：`dist/Micasa-<version>-x64.msi`。

## 许可

MIT，见 [LICENSE](LICENSE)。第三方组件和许可证见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 反馈

欢迎提 issue：bug、格式兼容问题、性能问题、UI 细节都可以。

如果某个文件打不开或很慢，请尽量提供：

- Windows 版本 / 屏幕分辨率
- 文件格式、像素尺寸、文件大小
- 是否安装了 WebP / HEIF / HEVC / AV1 扩展
- 复现步骤；能提供测试图更好

Micasa 没有遥测，不会上传任何文件或使用记录。
