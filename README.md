# Micasa image viewer

> **A lightning-fast, Picasa-like image viewer built with Rust.**

[English](README.en.md) · 简体中文

我用了很多年 Picasa Photo Viewer 的提取版——双击就能看图，几乎没有界面负担。但它在图像显示上有一些绕不过去的问题：CMYK 偏色、超大图打开慢、放大之后细节跟不上。所以我决定用 Rust 写一个：保留它的轻快，把这些毛病修掉。

名字来自西班牙语 **mi casa**（我的家）——照片本来就该待在家里，而不是被导入到某个云端账户里。

---

## 特点

- **一个 exe，约 380 KB**，无第三方 DLL、无安装包、无运行时依赖
- **打开即看**：全屏显示，桌面做模糊背景，图片居中且不铺满屏幕
- **支持系统能解的格式**：JPEG / PNG / TIFF / BMP / GIF / WebP / HEIC 等（取决于系统解码器），自动应用 EXIF 方向
- **大图不炸内存**：按显示分辨率解码，而不是按原图分辨率
- **缩放跟手**：以光标为锚点，松手后按需重新解码更高分辨率并淡入
- **两种形态**：全屏 / 窗口，双击标题条切换，窗口支持 Aero Snap
- **单实例**：再次打开图片会复用已有窗口

## 使用

```cmd
micasa.exe "D:\Photos\example.jpg"
```

也可以把图片直接拖到 `micasa.exe` 上。

| 操作 | 行为 |
|---|---|
| 滚轮 | 以光标为锚点缩放 |
| 放大后拖动 | 平移（边界有橡皮筋） |
| 双击图片 | 在「适应窗口」和「100%」之间切换 |
| 单击图片 | 显示 / 隐藏悬浮层 |
| 单击图片外围 | 切换窗口 / 全屏 |
| 双击标题条 | 全屏 |
| 拖动标题条 | 移动窗口 |
| ← / → | 上一张 / 下一张 |
| R / Shift+R | 顺时针 / 逆时针旋转 90° |
| 0 / 1 | 适应窗口 / 100% |
| F11 | 窗口 / 全屏 |
| Esc | 关闭 |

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

## 技术

原生 Win32 + Direct2D + DirectComposition，解码走系统的 Windows Imaging Component（WIC）。没有 Electron、没有 .NET、没有第三方 GUI 框架。

- 渲染：D3D11 + DXGI 合成交换链 + Direct2D 1.1
- 解码：WIC，独立线程，EXIF 方向在 CPU 侧应用
- 背景：全屏时抓取桌面快照并做盒式模糊；窗口模式使用系统亚克力

## 状态

早期版本。已经能用，但还在补功能和打磨细节。欢迎提 issue。

## 许可

暂未确定（All rights reserved）。
