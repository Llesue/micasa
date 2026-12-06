# Micasa image viewer

> **A lightning-fast, Picasa-like image viewer built with Rust.**

[English](README.en.md) · 简体中文

我用了很多年 Picasa Photo Viewer 的提取版——双击就能看图，几乎没有界面负担。但它在图像显示上有一些绕不过去的问题：CMYK 偏色、超大图打开慢、放大之后细节跟不上。所以我决定用 Rust 写一个：保留它的轻快，把这些毛病修掉。

名字来自西班牙语 **mi casa**（我的家）——照片本来就该待在家里，而不是被导入到某个云端账户里。

---

## 特点

- **一个 exe，约 1 MB**，无第三方 DLL、无运行时依赖；另提供可选安装包（开始菜单 / 文件关联 / 卸载）
- **打开即看**：全屏显示，桌面做模糊背景，图片居中且不铺满屏幕
- **支持系统能解的格式**：JPEG / PNG / TIFF / BMP / GIF / WebP / HEIC 等（取决于系统解码器），自动应用 EXIF 方向
- **SVG / SVGZ**：内置简单矢量渲染，支持 path / rect / circle / ellipse / line / polyline / polygon、viewBox、transform 和透明度；支持 `<style>` 里的简单 class/id/tag 选择器（伪类、@media、var() 和完整级联不支持）；文本、渐变、滤镜不显示
- **GIF / APNG 动画**：自动播放，失焦/最小化暂停，循环次数遵循文件；缩放后不重置动画
- **多页 TIFF**：左右键在文件内部翻页，标题栏显示当前页
- **大图不炸内存**：按显示分辨率解码，而不是按原图分辨率
- **缩放跟手**：以光标为锚点，松手后按需重新解码更高分辨率并淡入
- **两种形态**：全屏 / 窗口，双击标题条切换，窗口支持 Aero Snap
- **底部缩略图条**：可开关，默认收起成底部一条粗线；鼠标靠近底部时滑出，滚轮横向滚动，点击切换
- **智能打开**：大图 fit；小图按 2/3/4 倍放大，且不超过 fit；极小图保证显示长边至少为 fit 长边的 20%。完全不看扩展名，像素图标用整数倍最近邻放大
- **详情面板**：停靠右侧并挤压画面，显示 RGB 直方图、文件信息、相机/镜头/曝光参数；位置信息默认隐藏。点 ⓘ 或按 `I` 临时打开
- **单实例**：再次打开图片会复用已有窗口

## 安装

运行 `MicasaSetup-0.1.0.exe`，默认安装到 `C:\Program Files\Micasa`，创建开始菜单快捷方式，可选择创建桌面快捷方式。

安装包会把 Micasa 注册到“打开方式”和“默认应用”。Windows 10/11 不允许安装包静默修改默认程序；安装完成后可在“默认应用”中把 Micasa 设为默认（安装向导最后一页有入口）。

卸载：Windows 设置 → 应用 → 已安装的应用 → Micasa，或开始菜单里的“卸载 Micasa”。卸载时可以选择保留 `%APPDATA%\micasa\settings.ini`。

## 使用

直接双击 `micasa.exe`（不带参数）会弹出系统“打开图片”对话框。

```cmd
micasa.exe "D:\Photos\example.jpg"
```

也可以把图片直接拖到 `micasa.exe` 上。

| 操作 | 行为 |
|---|---|
| 滚轮 | 以光标为锚点缩放（可在设置里改成翻页，Ctrl+滚轮始终缩放） |
| 放大后拖动 | 平移（边界有橡皮筋） |
| 双击图片 | 在「智能/适应窗口」基点和 100% 之间切换 |
| 单击图片 | 显示 / 隐藏悬浮层 |
| 单击图片外围 | 切换窗口 / 全屏 |
| 双击标题条 | 全屏 |
| 拖动标题条 | 移动窗口 |
| ← / → | 上一张 / 下一张 |
| R / Shift+R | 顺时针 / 逆时针旋转 90° |
| 0 / 1 | 适应窗口 / 100% |
| I | 打开 / 关闭详情面板 |
| F11 | 窗口 / 全屏 |
| Esc | 逐层关闭菜单 / 面板，最后退出 |

## 设置

点右上角的三个点打开菜单：**设置 / 语言（中文 / English）/ 关于**。设置里的修改立即生效：

| 设置 | 选项 |
|---|---|
| 透明图片背景 | 无 / 白色棋盘 / 黑色棋盘 / 纯黑 / 纯白 |
| 图像动画 | 跟随系统 / 开启 / 关闭（只影响打开、关闭、翻页；预览帧→主图和精修淡入保留） |
| 默认浏览格式 | JPEG / PNG / GIF / BMP / TIFF / ICO / JPEG XR / DDS / SVG / WebP（WebP 动画 / HEIC / AVIF 需要系统扩展，默认关闭且分开控制；格式后面的 i 图标可以悬停查看 Store 安装入口） |
| 工具栏自动隐藏 | 1 秒 / 2.5 秒 / 5 秒 / 从不 |
| 滚轮行为 | 缩放 / 翻页 |
| 首尾循环 | 开 / 关 |
| 总是显示导航栏 | 开 / 关（默认关；关闭时底部缩略图条仍然会在鼠标靠近底部时弹出） |
| 详情默认展示 | 启动时打开详情面板；手动关闭只影响本次会话 |
| 打开时缩放 | 智能 / 适应窗口 / 100% |
| 全屏背景 | 桌面模糊 / 纯黑 |

配置保存在 `%APPDATA%\micasa\settings.ini`。如果 exe 同目录存在 `micasa.ini`，会优先使用它（便携模式）。

WebP / HEIC / AVIF 需要系统扩展。缺少扩展时程序会给出安装提示和按钮。

**WebP / WebP 动画**

- 打开 Microsoft Store 搜索 **WebP Image Extension**（发布者 Microsoft）
- 静态 WebP 和动画 WebP 在设置里分开勾选；动画 WebP 目前只显示首帧
- 或直接访问 <https://apps.microsoft.com/detail/9PG2DK419DRG>
- 命令行：`winget install --id 9PG2DK419DRG --source msstore`
- 安装后重启 micasa，再打开 WebP

**HEIC / AVIF**

- HEIC：需要 **HEIF Image Extension**，通常还要 **HEVC Video Extension**；提示卡片会同时给出两个按钮
- AVIF：需要 **AV1 Video Extension**；提示卡片会直接打开对应商店页
- 安装后重启 micasa
- 同样需要重启 micasa

## 构建

需要 Rust stable 和 MSVC 工具链：

```bash
cargo build --release --target x86_64-pc-windows-msvc
```

产物是 `target/x86_64-pc-windows-msvc/release/micasa.exe`。使用静态 CRT 链接，不需要安装 Visual C++ 运行库。

在 Linux 上交叉编译可以使用 [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin)：

```bash
cargo xwin build --release --target x86_64-pc-windows-msvc
```

安装包（可选，需要 NSIS）：

```bash
./scripts/build-installer.sh
```

产物是 `dist/MicasaSetup-<version>.exe`。

## 技术

原生 Win32 + Direct2D + DirectComposition，解码走系统的 Windows Imaging Component（WIC）。没有 Electron、没有 .NET、没有第三方 GUI 框架。

- 渲染：D3D11 + DXGI 合成交换链 + Direct2D 1.1
- 解码：WIC，独立线程，EXIF 方向在 CPU 侧应用
- 背景：全屏时抓取桌面快照并做盒式模糊；窗口模式使用系统亚克力

## 状态

早期版本。已经能用，但还在补功能和打磨细节。欢迎提 issue。

## 许可

MIT，见 [LICENSE](LICENSE)。
