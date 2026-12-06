# 技术方案 v2

> 代号：`micasa`（沿用目录名，产品名另议，见 §12）
> 目标平台：Windows 10 1809+ / Windows 11，x64
> 状态：草案，**待 §8 的 P0 验证门全部通过后才算定稿**
> 日期：2026-12-06
> 关系：替换 v1《Rust Windows 原生看图软件技术方案》，勘误见附录 A

---

## 0. 这一版改了什么

| 项 | v1 | v2 |
|---|---|---|
| 解码 | libvips 一把梭 | 按格式分策略，明确哪些能"秒开"、哪些不能 |
| CMYK | `colourspace` 自动转 | 走 ICC，v1 的调用在 CMYK 上必然报错 |
| 大图 | 假装能按区域读 JPEG | JPEG 只能缩略图 + 后台全解，只有 tiled TIFF 能真区域读 |
| 线程 | 没写 | 解码线程独占 vips（`VipsImage` 是 `!Send`） |
| 纹理 | 每帧 `load_texture` | 固定 `TextureHandle` 原地 `set` + 交叉淡入 |
| 验收 | 没有指标 | 8 项可测指标 + 7 个 P0 验证门 |
| 示例代码 | 全部不可编译 | 对照 libvips 2.3 实际 API 签名 |

---

## 1. 范围

### 1.1 做

- 单图查看器：打开 → 全貌 → 缩放/平移 → 细节
- 格式：JPEG、PNG、BMP、WebP、GIF（动画）、TIFF（含 tiled / 金字塔）、PSD（合成图）、HEIC/AVIF（可选）
- 色彩：CMYK、ICC、16bit 降位
- Windows 原生外观，桌面毛玻璃背景

### 1.2 不做（第一期）

- 图片库、缩略图墙、搜索、人脸 —— 另立 M5 方案
- 任何编辑功能
- 跨平台
- RAW —— 第二期

### 1.3 先解决一处需求矛盾

v1 同时要求"桌面毛玻璃"和"图片不铺满桌面"，这两句放在一起没有唯一解。本方案的定义：

1. 打开图片 → 生成一个**覆盖当前显示器工作区**的无边框透明窗口
2. DWM 让窗口后方呈现模糊（毛玻璃）
3. 图片本身按"适应工作区 × 0.9"居中显示，**不铺满**
4. 点击图片以外的区域 / `Esc` / 再次按打开键 → 关闭

即："不铺满"指图片，不指窗口。窗口必须铺满，否则没有可模糊的区域。

---

## 2. 验收指标

| 指标 | 目标 | 测量方式 |
|---|---|---|
| 首帧（≤100MP JPEG） | ≤ 150 ms | 冷启动，打开到第一张图可见 |
| 首帧（1GB tiled TIFF） | ≤ 250 ms | 同上 |
| 首帧（≤24MP PNG） | ≤ 300 ms | 同上 |
| 缩放响应 | CPU ≤ 8 ms/帧，无掉帧 | 连续滚轮 3 秒，帧时间 p99 |
| 静止精修 | ≤ 400 ms 出全清图 | 停止手势后计时 |
| 常驻内存 | ≤ 350 MB（100MP 图） | 任务管理器 + `tracked_get_mem` |
| 显存 | ≤ 512 MB | 纹理预算硬上限，超了必须回收 |
| 冷启动到窗口可见 | ≤ 300 ms | |
| 安装体积 | ≤ 60 MB | 含 vips DLL |
| 崩溃隔离 | 畸形文件不得带走主进程 | 20 个 fuzz 样本 |

这些是**目标值**。P0 验证后按实测回写本表，不达标就要在设计上改，不是改指标。

---

## 3. 架构

```
┌─────────────────── UI 线程 (winit + egui + wgpu) ───────────────────┐
│ 输入 → ViewState(zoom/pan) → 可见区域 → RenderRequest{id,generation} │
│                                              │            ▲          │
│                        TextureHandle::set ◄──┘            │ Vec<u8>  │
└───────────────────────────────────────────────────────────┼──────────┘
                                                            │
┌─────────────── 解码线程/进程（独占 libvips）───────────────┴──────────┐
│ 取消令牌 → 打开/缩略图/区域精修 → ICC 转 sRGB → RGBA8 → 回传        │
└──────────────────────────────────────────────────────────────────────┘
```

三条硬约束（v1 没写，但决定整个设计）：

1. **`libvips::VipsImage` 是 `!Send + !Sync`**（docs.rs 自动 trait 就这么标）。图像句柄不能跨线程。所以解码线程必须自己持有 `VipsImage` 从打开活到关闭，主线程只拿 `Vec<u8>`。
2. **vips 自带线程池**（`concurrency_set`），不要再套 rayon / tokio 的阻塞池，线程数会相乘。
3. **所有 vips 调用只在一个线程里**，避免 vips 全局状态（cache、error buffer）竞争。

---

## 4. 平台层

### 4.1 毛玻璃：按系统版本分档

| 系统 | API | 说明 |
|---|---|---|
| Win11 22621+ | `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE = 3 /* Transient */)` | 真正的 Acrylic，模糊窗口后方内容 |
| Win11 22000–22620 | `DWMWA_MICA_EFFECT`（attr 1029） | 未文档化但可用 |
| Win10 1809+ | `SetWindowCompositionAttribute` + `ACCENT_ENABLE_ACRYLICBLURBEHIND` | 经典亚克力 |
| 兜底 | 半透明深色底 | 任何情况都不能黑屏 |

**不要用 `DwmEnableBlurBehindWindow`**：Win8 起就不再产生模糊，Win10/11 上只会让窗口变透明。v1 把它标成"推荐"是错的。

用 `window-vibrancy` 0.8 而不是手写：它封装了上面几个 API（包括未文档化的 `SetWindowCompositionAttribute` 和 `ACCENT_POLICY`），覆盖 Win7/10/11，省掉一堆 `windows` crate 里根本不存在的符号。

```rust
window_vibrancy::apply_acrylic(&window, Some((18, 18, 18, 125)))?;
```

**风险**：wgpu 的 DX12 交换链默认不保留 alpha，透明窗口叠 DWM 模糊经常输出黑底。这是 P0-1。失败时的备选，按优先级：

1. 换 Vulkan 后端试
2. `DirectComposition` + `IDCompositionVisual` 挂 swapchain
3. **截屏模糊**：窗口显示前抓一次桌面 → 降到 1/4 → 两次 box blur → 放大当背景纹理。视觉上与 DWM 模糊几乎一致，开销 < 10 ms，且完全可控

第 3 条成本极低，spike 时顺手做了当保底。

### 4.2 窗口几何

- `current_monitor().work_area`（不是 `size`，要避开任务栏）
- 窗口 = 工作区全尺寸，`with_decorations(false)` + `with_transparent(true)`
- 适配比例 = `min(work_w/img_w, work_h/img_h, 1.0) * 0.9`
- 多显示器：跟随鼠标所在屏；跨屏拖动时按新屏的 work_area 重算
- DPI：`scale_factor` 变化只重算 fit 比例与 UI 布局，**不重算图像像素**

---

## 5. 解码层

### 5.1 按格式分策略

| 格式 | 随机区域读 | 首帧 | 细节 | 备注 |
|---|---|---|---|---|
| JPEG | ❌ | `thumbnail(width=2048)`，走 DCT 缩放 | 1/8 → 1/4 → 1/2 → 1 四级 | 大图必然有一次全解，放后台 |
| PNG | ❌ | 全解（>64MP 拒绝并提示） | 全解缓存 | 无渐进解码 |
| Tiled TIFF | ✅ | 直接按视口 `extract_area` | 按需读瓦片 | 唯一真"秒开"的格式 |
| Strip TIFF | 部分 | 顺序扫到视口 | 全解缓存 | |
| WebP | ❌ | `thumbnail` | 全解 | 动图取首帧 |
| GIF | ❌ | 首帧 | 全解（≤200 帧） | 动画单独通道播 |
| PSD / PSB | ❌ | 只读合成图 | 全解 | 图层不支持，libvips 也不支持 |
| HEIC / AVIF | 部分 | `thumbnail` | 全解 | 需 libheif 编进 vips |
| RAW | — | 第二期 | | |

**直说**：只有 tiled / 金字塔 TIFF 能"读多少算多少"。JPEG 的秒开靠缩略图 + 后台全解，不是流式区域解码。v1 §4 的"JPEG 支持偏移访问"是错的，这一条会导致整个性能模型崩塌。

### 5.2 打开流程

1. 读元数据：宽高、`get_orientation()`、ICC、格式
2. EXIF 方向 2–7 在**渲染时**应用，不依赖各 loader 的 autorotate 行为（不一致）
3. 立刻请求 `thumbnail(2048)` 上屏 —— 这就是首帧
4. 空闲时后台请求全分辨率视口图（或 1/2 级）
5. 缩放/平移：用已有位图让 GPU 拉伸；手势停止 80 ms 后请求对应级别
6. 级别切换交叉淡入 120 ms，避免"跳变"

### 5.3 CMYK / ICC

v1 写的 `img.colourspace(Interpretation::Srgb)` 在 CMYK 上**必然报错**：`vips_colourspace` 只支持 RGB ↔ Lab / XYZ / Yxy / B-W，没有 CMYK 路线，报 `no known route from cmyk to srgb`。必须走 ICC：

```rust
use libvips::{ops, VipsImage, ops::{Intent, Interpretation}};

/// 把任意输入转成 sRGB。cmyk_fallback 是内置的 CMYK profile 路径。
fn to_srgb(img: &VipsImage, cmyk_fallback: &str) -> libvips::Result<VipsImage> {
    let interp = img.get_interpretation()?;

    if interp != Interpretation::Cmyk {
        // 普通 RGB：优先用内嵌 profile，没有就按行业惯例当 sRGB 原样返回
        let opts = ops::IccTransformOptions { embedded: true, ..Default::default() };
        return ops::icc_transform_with_opts(img, "srgb", &opts).or(Ok(img.clone()));
    }

    // CMYK：必须显式给一个 CMYK 输入 profile，否则无法定义"墨量"
    ops::icc_transform_with_opts(
        img,
        "srgb",
        &ops::IccTransformOptions {
            input_profile: Some(cmyk_fallback.to_string()),
            intent: Intent::Relative,
            black_point_compensation: true,
            ..Default::default()
        },
    )
}
```

要点：

- 内嵌 profile 优先，缺失时退回内置 **FOGRA39**（ECI 授权允许再分发；不要打包 Adobe 的 profile）
- 没有 profile 的 CMYK JPEG 还有 Adobe APP14 的反相问题，较新 vips 会处理，但仍必须用测试图验证
- ICC 转换是 CPU 密集的（海报级 CMYK TIFF 几十到几百毫秒），v1 的"无额外开销"不成立
- 显示器 ICC：第一期输出 sRGB，设置里留开关；广色域屏的二次转换放 M3
- **必须有测试集**：4 张 CMYK JPEG（有/无内嵌 profile × 正相/反相）+ 1 张 CMYK TIFF + 1 张 16bit PNG，跟 Photoshop 目视比对

### 5.4 进程隔离

libvips 是 C。打开陌生文件 = 让 C 解析不可信输入，这是"Rust 写的所以安全"这句话唯一的漏洞。

- 解码放到**独立子进程**（`std::process::Command` + stdin/stdout 自定义帧协议，或 `interprocess`）
- 子进程崩溃 → 主进程显示"无法打开"，记录路径，不重试
- 主进程从此不会因解码器崩溃而消失
- 第一期可以先用线程实现，但**接口按进程边界设计**（请求/响应/取消全部经通道），第二期换成进程不改调用方

这不是洁癖：看图软件 90% 的崩溃来自解码器，而 vips 的 bug 你修不了。

---

## 6. 渲染与交互

### 6.1 egui 的定位

- egui 只做 chrome：工具栏、状态条、设置、错误提示
- 图片区域用 `egui_wgpu::CallbackTrait` 自定义绘制：背景层 + 前景层，两张纹理做交叉淡入
- **不要** `ctx.load_texture` 每帧新建（名字不去重，每次都是新纹理）。持有 `TextureHandle`，内容变化时 `handle.set(image, options)` 原地更新
- 单张纹理不超过 `max_texture_dimension_2d`，大图按 2048 或 4096 分块

### 6.2 缩放数学

统一约定：`screen = image * zoom + pan`

```rust
/// 以光标为锚点缩放：光标下的图像点保持不动
fn zoom_at(view: &mut View, cursor: Vec2, factor: f32) {
    let anchor = (cursor - view.pan) / view.zoom;      // 光标下的图像坐标
    view.zoom = (view.zoom * factor).clamp(view.min_zoom, view.max_zoom);
    view.pan = cursor - anchor * view.zoom;            // 反解 pan
    view.fit_mode = false;
}
```

- egui 的 `zoom_delta()` 是**乘性因子**（1.1 = 放大 10%），直接 `zoom *= delta`。v1 的 `1.0 + delta * 0.1` 是错的
- winit 的 `MouseWheel` 是离散行数，映射成 `1.1f32.powi(lines)`
- 缩放下限 = 适配比例 × 0.5，上限 = 8×（再大只是像素放大）
- 适配状态下拖拽 = 切上一张/下一张（Picasa 习惯）；放大后才启用平移

### 6.3 请求节流

- 连续滚轮只改 `ViewState`，不触发解码
- `now - last_input > 80ms` 且视口偏移 > 1px → 发一次 `RenderRequest`
- 新请求发出时对旧请求置取消位（原子 bool，配合 vips `image_set_kill`）
- 结果回传校验 `id` 与 `generation`，过期直接丢，避免缩放时闪回旧图

---

## 7. 线程与数据流

| 角色 | 职责 |
|---|---|
| UI 线程 | winit 事件、egui、wgpu 提交、纹理更新 |
| 解码线程 | 独占 `VipsApp` 与所有 `VipsImage`，串行处理请求 |
| 通道 | `crossbeam_channel`，请求带 `id` + `generation` |
| 回传 | `Vec<u8>` RGBA8 + `(w, h)` + `generation` |

- `concurrency_set(num_cpus - 1)`，上限 8。再多只是和 UI 抢核
- 缩略图与精修用不同 `generation`，防止旧图覆盖新图
- 解码线程退出 = 释放全部 `VipsImage`，不依赖 Drop 顺序

---

## 8. P0 验证门

**全部通过才能进入 M1。** 每项限 1 天，代码放 `spike/`，不做产品化。

| # | 验证项 | 通过标准 | 失败后果 |
|---|---|---|---|
| P0-1 | 透明窗口 + DWM 模糊 + wgpu DX12 | 看到桌面被模糊，不是黑底/不透明 | 换 Vulkan，或改截屏模糊 |
| P0-2 | libvips 在 Windows 构建 | MSVC 下 build 通过、DLL 齐全、能跑 | 换纯 Rust 解码栈 |
| P0-3 | CMYK 正确性 | 4 张测试图与 Photoshop 目视一致 | 改 lcms2 手写管线 |
| P0-4 | 100MP JPEG 首帧 | ≤ 150 ms 出 2048 缩略图 | 预生成缩略图 sidecar |
| P0-5 | 1GB tiled TIFF | 打开 ≤ 250 ms，随机跳转 ≤ 60 ms | 加 sidecar 金字塔 |
| P0-6 | 崩溃隔离 | 20 个畸形文件后主进程存活 | 上子进程 |
| P0-7 | 显存上限 | 8K 图连续缩放 5 分钟不涨 | 修纹理缓存 |

---

## 9. 里程碑

| 阶段 | 周期 | 内容 | 出口条件 |
|---|---|---|---|
| M0 验证 | 1 周 | P0-1 ~ P0-7 | 结论表回写本文档 |
| M1 能看 | 2 周 | winit + wgpu + egui，打开 JPEG/PNG，适配显示，缩放平移，毛玻璃 | 首帧与缩放指标达标 |
| M2 能看大图 | 2 周 | 解码线程、分级、精修、取消、tiled TIFF | 100MP / 1GB 场景达标 |
| M3 格式与色彩 | 2 周 | CMYK/ICC、16bit、PSD、WebP、GIF 动画、EXIF | 测试集全过 |
| M4 发布 | 1 周 | 打包、签名、崩溃上报、体积优化、文件关联 | 体积 ≤ 60MB，签名通过 |
| M5 图片库 | 另立 | 缩略图墙、索引、搜索 | — |

每个 M 结束跑一遍 §2，贴数据，不达标不进下一个。

---

## 10. 打包与合规

- **vips 是 LGPL-2.1**：动态链接 + 提供 DLL 替换途径 + 附声明，闭源可商用；静态链接进单文件会触发传染
- 运行时 DLL 约 30–40 个，解压后 40–60 MB
- **不要用 UPX**：Defender 误报率极高，还会干扰 Authenticode 校验
- 体积：`opt-level="z"`、`lto="fat"`、`strip=true`、`panic="abort"`
- 分发需要代码签名证书，否则 SmartScreen 拦截
- 构建只能在 Windows 或 `windows-latest`；Linux 上 `cargo xwin build --target x86_64-pc-windows-msvc` 只能做类型检查，不能出包

---

## 11. 风险登记

| 风险 | 概率 | 影响 | 缓解 |
|---|---|---|---|
| wgpu 透明失败 | 高 | 核心卖点没了 | P0-1 + 截屏模糊退路 |
| JPEG 大图首帧不达标 | 中 | 体感差 | 预生成 sidecar 缩略图 |
| vips 崩溃 | 中 | 用户流失 | 子进程隔离 |
| 体积超 60MB | 中 | 下载转化 | 裁剪 loader |
| LGPL 合规 | 低 | 法务 | 动态链接 + 声明 |
| 范围蔓延到图片库 | 高 | 严重延期 | M5 单独立项 |

---

## 12. 命名

不阻塞开发，代号继续用 `micasa`（目录名）。结论：

- `pikasa`：明确商标风险，公开分发不要用
- `micasa`：风险低一个量级，但已被多方注册/占用，搜索辨识度差
- 公开前自己去商标局官网查，**不要引用任何二手注册号**（包括 v1 里给的那两个）

---

## 附录 A：v1 勘误

| v1 的说法 | 事实 |
|---|---|
| `colourspace(Srgb)` 处理 CMYK | 无 CMYK 路线，运行时报错，必须 ICC |
| "CMYK 转 sRGB 自动完成，无额外开销" | 必须显式 ICC，且 CPU 密集 |
| "JPEG 支持偏移访问" | JPEG 无随机访问，只能全解或 DCT 缩放 |
| `SetWindowCompositionAttribute` 在 `windows` crate | 不在，是未文档化 API；用 `window-vibrancy` |
| `DwmEnableBlurBehindWindow` 是推荐做法 | Win8 起失效，只让窗口透明 |
| `Data: &[0u8]` | 类型错误，要 `ACCENT_POLICY` 指针 + 长度 |
| 每帧 `ctx.load_texture` | 每帧新建纹理，4K 下约 2 GB/s 上传 |
| 缩放公式 `(pan+mouse_x)*(zoom/old)-mouse_x` | 量纲错误，正确见 §6.2 |
| `winit::platform::windows::WindowExtWindows` | winit 0.30 已移除，改用 `window_handle()` |
| `libvips-8.16.dll` | 实际是 `libvips-42.dll` + 30 余个依赖 |
| UPX 压缩 | 不推荐，AV 误报 + 干扰签名 |
| 体积 20–40 MB | 偏乐观，全 loader 40–60 MB |
| `img.interpretation()` | 实际是 `get_interpretation() -> Result<Interpretation>` |
| §5 "运行示例" | 全部是虚构 API，不能当代码用 |
