# micasa

一个极简的 Windows 看图器。Rust + 原生 Win32 + WIC + Direct2D，单个 exe，无第三方 DLL。

对标的是 `PicasaPhotoViewer.exe`，不是整个 Picasa：双击打开、秒出图、全屏看、随时缩回窗口。

## 现在能用的

- 全屏打开，桌面快照 + 高斯模糊背景
- WIC 解码（JPEG/PNG/TIFF/BMP/GIF 等系统支持的格式），自动应用 EXIF 方向
- 滚轮以光标为锚点缩放，放大后拖拽平移，双击切 fit / 100%
- 同文件夹左右翻页（方向键或屏幕两侧箭头）
- 单击图片外围 → 缩成窗口；窗口里拖标题条移动、拖边缘拉伸；点 ⇱ 或 F11 回全屏
- 窗口模式使用系统亚克力（Win11 背景材质 / Win10 Acrylic），失败自动退纯深色
- 打开、翻页有交叉过渡；界面全隐时光标一起隐藏
- 单实例：再打开图片会复用已开的窗口
- 右上胶囊：⇱ 切形态、↺ ↻ 旋转（写 EXIF，不重编码）、✕ 关闭
- 鼠标静止 2.5 秒，界面元素淡出

## 还没做的

- HEIC/AVIF（依赖系统商店扩展）
- PSD 合成图
- 文件关联 / 设为默认应用
- 拖放文件到窗口（现在只能拖到 exe 上）
- 预取下一张

## 调试开关

| 环境变量 | 作用 |
|---|---|
| `MICASA_SHOT=<path>` | 第一帧画完后把窗口内容存成 PNG |
| `MICASA_WINMODE=1` | 启动后立刻切到窗口模式 |
| `MICASA_QUIET=1` | 失败时不弹消息框，直接退出 |
| `MICASA_WINBIG=1` | 窗口模式刻意比图片大一圈，方便观察亚克力 |
| `MICASA_CLASS` / `MICASA_LOG` | 隔离测试用：独立窗口类名与日志路径 |

## 构建

所有编译都在 `parasite` 上跑，本机只编辑文件：

```bash
./scripts/build-remote.sh check          # 类型检查
./scripts/build-remote.sh build --release # 出 exe（走 cargo-xwin）
```

产物在 `parasite:~/micasa/target/x86_64-pc-windows-msvc/release/micasa.exe`。

真机验证：

```bash
scp /tmp/opencode/micasa.exe laptop:micasa-test/
ssh laptop 'powershell -File %USERPROFILE%\micasa-test\test-on-laptop.ps1'
```

失败时看 `%TEMP%\micasa.log`，远程没有控制台，日志是唯一的诊断手段。

## 结构

| 文件 | 职责 |
|---|---|
| `src/app.rs` | 状态机、输入、布局、绘制顺序 |
| `src/window.rs` | 窗口类、消息循环、显示器与 DPI |
| `src/render.rs` | D3D11 + DXGI + D2D + DWrite |
| `src/decode.rs` | WIC 解码线程（独占 COM 对象） |
| `src/backdrop.rs` | 抓屏 + 降采样 + 盒式模糊 |
| `src/view.rs` | 缩放/平移数学（中心点表示） |
| `src/files.rs` | 文件夹枚举、自然排序、EXIF 方向读取 |
| `src/rotate.rs` | 改写 EXIF Orientation |

## 体积

Release 约 210 KB（静态 CRT），不依赖任何运行库。
