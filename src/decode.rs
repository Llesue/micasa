//! WIC 解码线程。
//!
//! 约束：WIC 对象不跨线程。解码线程独占 factory 与解码器，
//! 只把 RGBA 像素回传给 UI 线程。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Imaging::{
    IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeHighQualityCubic, WICDecodeMetadataCacheOnDemand, WICRect,
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppCMYK, GUID_WICPixelFormat32bppPBGRA,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::i18n::t;
use crate::files;

pub const WM_FRAME_READY: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub struct Frame {
    pub gen: u64,
    pub refine: bool,
    /// 是否为缩略图占位帧
    pub preview: bool,
    /// 位图实际尺寸
    pub width: u32,
    pub height: u32,
    /// 原图显示尺寸（已应用方向），用于布局
    pub disp_w: u32,
    pub disp_h: u32,
    /// 原图最长边，用于判断是否已经解到极限，避免小图反复精修
    pub full_side: u32,
    /// 是否真的含有半透明像素（决定要不要画棋盘格底）
    pub has_alpha: bool,
    /// GIF 动画帧（第一帧同时放在 pixels 里）
    pub anim: Option<crate::gif::Anim>,
    /// 多页 TIFF 的当前页（0 基）和总页数
    pub page: u32,
    pub pages: u32,
    /// 静态大图的视口裁剪；None 表示整图
    pub crop: Option<CropRect>,
    pub pixels: Vec<u8>,
}

pub enum Event {
    Frame(Frame),
    Error { gen: u64, message: String },
    CropFailed { gen: u64, message: String },
}

pub enum Job {
    Open { path: PathBuf, gen: u64, max_side: u32, page: u32 },
    Refine { path: PathBuf, gen: u64, max_side: u32, page: u32 },
    Crop { path: PathBuf, gen: u64, crop: CropRect, max_side: u32, page: u32 },
    Quit,
}

pub struct Decoder {
    tx: Sender<Job>,
    latest: Arc<AtomicU64>,
    pub events: Receiver<Event>,
}

impl Decoder {
    pub fn spawn(hwnd: HWND) -> Self {
        let (job_tx, job_rx) = channel::<Job>();
        let (evt_tx, evt_rx) = channel::<Event>();
        let latest = Arc::new(AtomicU64::new(0));
        let latest_for_worker = latest.clone();

        let hwnd_raw = hwnd.0 as isize;
        std::thread::Builder::new()
            .name("wic-decode".into())
            .spawn(move || {
                let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                worker(hwnd, evt_tx, job_rx, latest_for_worker);
            })
            .expect("spawn decode thread");

        Self { tx: job_tx, latest, events: evt_rx }
    }

    pub fn request(&self, path: PathBuf, gen: u64, max_side: u32, page: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        let _ = self.tx.send(Job::Open { path, gen, max_side, page });
    }

    /// 同一个文件换分辨率重新解码（放大后的精修）
    pub fn refine(&self, path: PathBuf, gen: u64, max_side: u32, page: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        let _ = self.tx.send(Job::Refine { path, gen, max_side, page });
    }

    /// 静态大图只解可见区域，max_side 是裁剪位图的长边上限。
    pub fn crop(&self, path: PathBuf, gen: u64, crop: CropRect, max_side: u32, page: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        let _ = self.tx.send(Job::Crop { path, gen, crop, max_side, page });
    }

    pub fn is_latest(&self, gen: u64) -> bool {
        self.latest.load(Ordering::SeqCst) == gen
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Quit);
    }
}

fn worker(hwnd: HWND, tx: Sender<Event>, rx: Receiver<Job>, latest: Arc<AtomicU64>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let factory: IWICImagingFactory = match unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(f) => f,
        Err(e) => {
            let _ = tx.send(Event::Error { gen: 0, message: format!("{}: {e}", t("WIC 初始化失败", "WIC init failed")) });
            return;
        }
    };

    while let Ok(job) = rx.recv() {
        let (path, gen, max_side, refine, page, crop) = match job {
            Job::Open { path, gen, max_side, page } => (path, gen, max_side, false, page, None),
            Job::Refine { path, gen, max_side, page } => (path, gen, max_side, true, page, None),
            Job::Crop { path, gen, crop, max_side, page } => (path, gen, max_side, false, page, Some(crop)),
            Job::Quit => break,
        };

        if latest.load(Ordering::SeqCst) != gen {
            continue;
        }

        if crop.is_none() && !refine && page == 0 {
            if let Some(p) = decode_preview(&factory, &path, gen) {
                if latest.load(Ordering::SeqCst) == gen {
                    let _ = tx.send(Event::Frame(p));
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_FRAME_READY,
                            Default::default(),
                            Default::default(),
                        );
                    }
                }
            }
        }

        match decode_one(&factory, &path, gen, max_side, refine, page, crop) {
            Ok(mut frame) => {
                if latest.load(Ordering::SeqCst) == gen {
                    frame.crop = crop;
                    let _ = tx.send(Event::Frame(frame));
                }
            }
            Err(message) => {
                if latest.load(Ordering::SeqCst) == gen {
                    if crop.is_some() {
                        let _ = tx.send(Event::CropFailed { gen, message });
                    } else {
                        let _ = tx.send(Event::Error { gen, message });
                    }
                }
            }
        }

        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_FRAME_READY, Default::default(), Default::default());
        }
    }
}



/// 从 JPEG 的 APP2 段里提取内嵌 ICC（WIC 的 GetColorContexts 不可靠）
pub(crate) fn extract_icc(path: &std::path::Path) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    let mut chunks: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut i = 2usize;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = data[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 || i + 2 + len > data.len() {
            break;
        }
        if m == 0xE2 && len > 16 && &data[i + 4..i + 16] == b"ICC_PROFILE\0" {
            let seq = data[i + 16];
            let body = &data[i + 18..i + 2 + len];
            chunks.push((seq, body.to_vec()));
        }
        i += 2 + len;
    }
    if chunks.is_empty() {
        return None;
    }
    chunks.sort_by_key(|(seq, _)| *seq);
    let mut out = Vec::new();
    for (_, c) in chunks {
        out.extend_from_slice(&c);
    }
    Some(out)
}

/// 有些编码器（例如微信导出）把 JPEG 组件 ID 写成 0/1/2，
/// WIC 会因此跳过 YCbCr 转换，画面变暗发绿。这里把 ID 改回 1/2/3。
fn jpeg_component_ids(buf: &[u8]) -> Option<Vec<u8>> {
    let mut i = 2usize;
    while i + 10 < buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = buf[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        if (0xC0..=0xC2).contains(&m) {
            let n = buf[i + 9] as usize;
            let base = i + 10;
            if n == 0 || base + n * 3 > buf.len() {
                return None;
            }
            return Some((0..n).map(|k| buf[base + k * 3]).collect());
        }
        i += 2 + len;
    }
    None
}

fn patch_component_ids(buf: &mut [u8]) -> bool {
    let mut i = 2usize;
    while i + 10 < buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = buf[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return false;
        }
        let len = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if len < 2 {
            return false;
        }
        if (0xC0..=0xC2).contains(&m) {
            let n = buf[i + 9] as usize;
            let base = i + 10;
            let mut changed = false;
            for k in 0..n {
                let id = base + k * 3;
                if id < buf.len() && buf[id] != (k as u8 + 1) {
                    buf[id] = k as u8 + 1;
                    changed = true;
                }
            }
            return changed;
        }
        i += 2 + len;
    }
    false
}

/// 如果组件 ID 不标准，读入整个文件、修正后从内存解码。
pub(crate) fn open_decoder(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
) -> std::result::Result<(windows::Win32::Graphics::Imaging::IWICBitmapDecoder, Option<windows::Win32::Graphics::Imaging::IWICStream>), String> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut head = [0u8; 4096];
    let n = std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or(0);

    // 只有 JPEG 才做组件 ID 修补。PNG 压缩数据里也可能出现 0xFFC0，
    // 误判会把图片字节改坏（snakeRoyale-17.png 就是一例）。
    let is_jpeg = n >= 2 && head[0] == 0xFF && head[1] == 0xD8;
    let weird = is_jpeg
        && jpeg_component_ids(&head[..n])
            .map(|ids| ids != (1..=ids.len() as u8).collect::<Vec<_>>())
            .unwrap_or(false);

    unsafe {
        if weird {
            let mut bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", t("读取失败", "Read failed")))?;
            patch_component_ids(&mut bytes);
            crate::log::line("jpeg component ids patched");
            let stream = factory.CreateStream().map_err(|e| e.to_string())?;
            stream
                .InitializeFromMemory(&bytes)
                .map_err(|e| format!("{}: {e}", t("流初始化失败", "Stream init failed")))?;
            let decoder = factory
                .CreateDecoderFromStream(
                    &stream,
                    std::ptr::null(),
                    WICDecodeMetadataCacheOnDemand,
                )
                .map_err(|e| codec_hint(path, format!("{}: {e}", t("打开失败", "Open failed"))))?;
            Ok((decoder, Some(stream)))
        } else {
            let decoder = factory
                .CreateDecoderFromFilename(
                    windows::core::PCWSTR(wide.as_ptr()),
                    None,
                    windows::Win32::Foundation::GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .map_err(|e| codec_hint(path, format!("{}: {e}", t("打开失败", "Open failed"))))?;
            Ok((decoder, None))
        }
    }
}

/// 给缺少系统 codec 的格式一个可操作的提示。
fn codec_hint(path: &std::path::Path, message: String) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "webp" => format!("{message}（需要 WebP Image Extension）"),
        "heic" | "heif" => format!("{message}（需要 HEIF Image Extensions）"),
        "avif" => format!("{message}（需要 AVIF / AV1 扩展）"),
        "psd" | "psb" => format!("{message}（PSD 暂不支持，请导出为 PNG 或 TIFF）"),
        "jxl" => format!("{message}（需要 JPEG XL 扩展）"),
        _ => message,
    }
}

/// 从解码器的内嵌缩略图生成占位帧。失败返回 None（那就直接等主图）。
/// 检测并裁掉缩略图里烘焙的黑边（相机常见：4:3 画布 + 3:2 图像）。
fn crop_bars(buf: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let dark_row = |y: u32| -> bool {
        (0..w).all(|x| {
            let i = ((y * w + x) * 4) as usize;
            buf[i] < 40 && buf[i + 1] < 40 && buf[i + 2] < 40
        })
    };
    let dark_col = |x: u32| -> bool {
        (0..h).all(|y| {
            let i = ((y * w + x) * 4) as usize;
            buf[i] < 40 && buf[i + 1] < 40 && buf[i + 2] < 40
        })
    };

    let mut top = 0;
    while top < h / 2 && dark_row(top) {
        top += 1;
    }
    let mut bottom = h;
    while bottom > h / 2 && dark_row(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0;
    while left < w / 2 && dark_col(left) {
        left += 1;
    }
    let mut right = w;
    while right > w / 2 && dark_col(right - 1) {
        right -= 1;
    }

    let (bw, bh) = (right - left, bottom - top);
    if bw < w / 3 || bh < h / 3 {
        // 裁得太狠，说明判断错了，保持原样
        return (buf.to_vec(), w, h);
    }
    if bw == w && bh == h {
        return (buf.to_vec(), w, h);
    }

    let mut out = vec![0u8; (bw * bh * 4) as usize];
    for y in 0..bh {
        let src = (((top + y) * w + left) * 4) as usize;
        let dst = (y * bw * 4) as usize;
        out[dst..dst + (bw * 4) as usize].copy_from_slice(&buf[src..src + (bw * 4) as usize]);
    }
    (out, bw, bh)
}

/// 预览帧太小，直接放大是"大马赛克"。先做两遍盒式模糊再交给 GPU 拉伸。
fn blur_preview(buf: &mut [u8], w: usize, h: usize, radius: i32) {
    if radius <= 0 || w < 3 || h < 3 {
        return;
    }
    let mut tmp = vec![0u8; buf.len()];
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                for d in -radius..=radius {
                    let xx = x as i32 + d;
                    if xx < 0 || xx >= w as i32 {
                        continue;
                    }
                    let i = (y * w + xx as usize) * 4;
                    acc[0] += buf[i] as u32;
                    acc[1] += buf[i + 1] as u32;
                    acc[2] += buf[i + 2] as u32;
                    n += 1;
                }
                let o = (y * w + x) * 4;
                tmp[o] = (acc[0] / n) as u8;
                tmp[o + 1] = (acc[1] / n) as u8;
                tmp[o + 2] = (acc[2] / n) as u8;
                tmp[o + 3] = 255;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                for d in -radius..=radius {
                    let yy = y as i32 + d;
                    if yy < 0 || yy >= h as i32 {
                        continue;
                    }
                    let i = (yy as usize * w + x) * 4;
                    acc[0] += tmp[i] as u32;
                    acc[1] += tmp[i + 1] as u32;
                    acc[2] += tmp[i + 2] as u32;
                    n += 1;
                }
                let o = (y * w + x) * 4;
                buf[o] = (acc[0] / n) as u8;
                buf[o + 1] = (acc[1] / n) as u8;
                buf[o + 2] = (acc[2] / n) as u8;
                buf[o + 3] = 255;
            }
        }
    }
}

fn decode_preview(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
    gen: u64,
) -> Option<Frame> {
    unsafe {
        let (decoder, _stream) = open_decoder(factory, path).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut sw = 0u32;
        let mut sh = 0u32;
        let _ = frame.GetSize(&mut sw, &mut sh);
        if sw == 0 || sh == 0 {
            return None;
        }
        let orientation = files::exif_orientation(path);
        let (dw, dh) = if orientation >= 5 { (sh, sw) } else { (sw, sh) };

        let thumb = frame.GetThumbnail().ok()?;
        let mut tw = 0u32;
        let mut th = 0u32;
        let _ = thumb.GetSize(&mut tw, &mut th);
        if tw == 0 || th == 0 {
            return None;
        }
        // CMYK 缩略图少见且转换复杂，直接跳过
        if thumb.GetPixelFormat().map(|g| g == GUID_WICPixelFormat32bppCMYK).unwrap_or(false) {
            return None;
        }

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &thumb,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                Default::default(),
            )
            .ok()?;
        let stride = tw * 4;
        let mut buf = vec![0u8; (stride * th) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;

        // EXIF 缩略图同样带方向标记，先转正
        let (buf, ow, oh) = apply_orientation(buf, tw, th, orientation);

        // 相机缩略图常见 4:3 画布 + 3:2 图像 + 黑边
        let (mut buf, tw, th) = crop_bars(&buf, ow, oh);

        // 按宽度取模糊半径：160px 的缩略图模糊 2-3 像素
        let radius = ((tw / 64) as i32).clamp(1, 6);
        blur_preview(&mut buf, tw as usize, th as usize, radius);

        crate::log::line(&format!(
            "preview {}x{} (crop {}x{}) blur={} for {}x{}",
            tw, th, ow, oh, radius, dw, dh
        ));
        let count = decoder.GetFrameCount().unwrap_or(1).max(1);
        Some(Frame {
            gen,
            refine: false,
            preview: true,
            width: tw,
            height: th,
            disp_w: if orientation >= 5 { sh } else { sw },
            disp_h: if orientation >= 5 { sw } else { sh },
            full_side: sw.max(sh),
            has_alpha: false,
            anim: None,
            page: 0,
            pages: count,
            crop: None,
            pixels: buf,
        })
    }
}

/// JPEG 没有 alpha 通道；其他格式扫一遍，避免给不透明图白画背景。
fn alpha_capable(path: &std::path::Path) -> bool {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) {
        Some(e) => !matches!(e.as_str(), "jpg" | "jpeg" | "jpe" | "jfif"),
        None => true,
    }
}

fn has_alpha_px(buf: &[u8]) -> bool {
    buf.chunks_exact(4).any(|p| p[3] != 255)
}

fn decode_one(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
    gen: u64,
    max_side: u32,
    refine: bool,
    page: u32,
    crop: Option<CropRect>,
) -> std::result::Result<Frame, String> {
    let t_all = std::time::Instant::now();

    // SVG/SVGZ：Direct2D 光栅化，不经过 WIC
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "svg" | "svgz"))
        .unwrap_or(false);
    if crop.is_some() {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let is_anim = ext == "gif"
            || (matches!(ext.as_str(), "png" | "apng") && crate::apng::is_apng(path));
        if is_svg || is_anim {
            return Err(t("该格式不支持视口裁剪", "crop is not supported for this format").into());
        }
    }
    if is_svg {
        let img = crate::svg::decode(path, max_side, factory)?;
        crate::log::line(&format!(
            "svg raster {}x{} disp {}x{}",
            img.width, img.height, img.disp_w, img.disp_h
        ));
        return Ok(Frame {
            gen,
            refine,
            preview: false,
            width: img.width,
            height: img.height,
            disp_w: img.disp_w,
            disp_h: img.disp_h,
            full_side: img.disp_w.max(img.disp_h),
            has_alpha: true,
            anim: None,
            page: 0,
            pages: 1,
            crop: None,
            pixels: img.pixels,
        });
    }

    // APNG：自己解动画；不支持的特性退回 WIC 静态 PNG
    if !refine
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "apng"))
            .unwrap_or(false)
        && crate::apng::is_apng(path)
    {
        match crate::apng::decode(path, max_side) {
            Ok(a) => {
                let pixels = a.frames[0].clone();
                crate::log::line(&format!(
                    "apng frames={} loops={} {}x{} -> {}x{}",
                    a.frames.len(),
                    a.loops,
                    a.disp_w,
                    a.disp_h,
                    a.width,
                    a.height
                ));
                return Ok(Frame {
                    gen,
                    refine: false,
                    preview: false,
                    width: a.width,
                    height: a.height,
                    disp_w: a.disp_w,
                    disp_h: a.disp_h,
                    full_side: a.disp_w.max(a.disp_h),
                    has_alpha: a.has_alpha,
                    anim: Some(a),
                    page: 0,
                    pages: 1,
                    crop: None,
                    pixels,
                });
            }
            Err(e) => crate::log::line(&format!("apng failed, static fallback: {e}")),
        }
    }

    // GIF 动画：自己合成帧；失败则退回 WIC 静态首帧
    if !refine
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gif"))
            .unwrap_or(false)
    {
        match crate::gif::decode(path, max_side) {
            Ok(a) => {
                let pixels = a.frames[0].clone();
                crate::log::line(&format!(
                    "gif frames={} loops={} {}x{} -> {}x{}",
                    a.frames.len(),
                    a.loops,
                    a.disp_w,
                    a.disp_h,
                    a.width,
                    a.height
                ));
                return Ok(Frame {
                    gen,
                    refine: false,
                    preview: false,
                    width: a.width,
                    height: a.height,
                    disp_w: a.disp_w,
                    disp_h: a.disp_h,
                    full_side: a.disp_w.max(a.disp_h),
                    has_alpha: a.has_alpha,
                    anim: Some(a),
                    page: 0,
                    pages: 1,
                    crop: None,
                    pixels,
                });
            }
            Err(e) => crate::log::line(&format!("gif anim failed, static fallback: {e}")),
        }
    }

    unsafe {
        let (decoder, _stream) = open_decoder(factory, path)?;
        let page_count = decoder.GetFrameCount().unwrap_or(1).max(1);
        let page = page.min(page_count - 1);

        let frame = decoder.GetFrame(page).map_err(|e| format!("{}: {e}", t("读取帧失败", "Frame read failed")))?;
        let t_open = t_all.elapsed();

        let mut sw = 0u32;
        let mut sh = 0u32;
        let _ = frame.GetSize(&mut sw, &mut sh);
        if sw == 0 || sh == 0 {
            return Err(t("图像尺寸为 0", "Image size is 0").into());
        }

        let orientation = files::exif_orientation(path);
        if crop.is_some() && orientation != 1 {
            return Err(t("旋转图暂不支持视口裁剪", "crop is not supported for rotated images").into());
        }
        let max_side = max_side.max(64);
        let (tw, th, scale) = if let Some(c) = crop {
            if c.w == 0
                || c.h == 0
                || c.x as u64 + c.w as u64 > sw as u64
                || c.y as u64 + c.h as u64 > sh as u64
            {
                return Err(t("裁剪区域越界", "crop rect is out of bounds").into());
            }
            let cw = c.w as f64;
            let ch = c.h as f64;
            let s = (max_side as f64 / cw.max(ch)).min(1.0);
            (
                ((cw * s).round() as u32).max(1),
                ((ch * s).round() as u32).max(1),
                s,
            )
        } else {
            let s = (max_side as f64 / sw.max(sh) as f64).min(1.0);
            (
                ((sw as f64 * s).round() as u32).max(1),
                ((sh as f64 * s).round() as u32).max(1),
                s,
            )
        };

        let is_cmyk =
            frame.GetPixelFormat().map(|g| g == GUID_WICPixelFormat32bppCMYK).unwrap_or(false);
        if crop.is_some() && is_cmyk {
            return Err(t("CMYK 暂不支持视口裁剪", "crop is not supported for CMYK").into());
        }
        let icc = if is_cmyk { extract_icc(path) } else { None };
        let is_jpeg = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "jpe" | "jfif"))
            .unwrap_or(false);

        // DCT 分级解码只对 JPEG 有意义，其他格式走通用缩放路径
        if !is_cmyk && is_jpeg {
            if let Ok(t) = frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>() {
                let (mut w, mut h) = (tw, th);
                let mut closest_ok = crop.is_some();
                if crop.is_none() && t.GetClosestSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 {
                    closest_ok = true;
                    // 如果返回的尺寸比请求大很多（JPEG 只会给 1/1、1/2、1/4、1/8），
                    // 往下问一档，避免为了接近 2880 而解全尺寸
                    if w > tw + tw / 2 {
                        let (mut w2, mut h2) = (tw * 3 / 4, th * 3 / 4);
                        if t.GetClosestSize(&mut w2, &mut h2).is_ok()
                            && w2 > 0
                            && w2 < w
                        {
                            w = w2;
                            h = h2;
                        }
                    }
                }
                if closest_ok {
                    let wic_rect = crop.map(|c| WICRect {
                        X: c.x as i32,
                        Y: c.y as i32,
                        Width: c.w as i32,
                        Height: c.h as i32,
                    });
                    let prc = wic_rect
                        .as_ref()
                        .map(|r| r as *const WICRect)
                        .unwrap_or(std::ptr::null());
                    let stride = w * 4;
                    let mut buf = vec![0u8; (stride * h) as usize];
                    let fmt = GUID_WICPixelFormat32bppPBGRA;
                    if t.CopyPixels(
                        prc,
                        w,
                        h,
                        &fmt,
                        windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                        stride,
                        &mut buf,
                    )
                    .is_ok()
                    {
                        crate::log::line(&format!(
                            "decode src={}x{} orient={} dct={}x{} max={} crop={}",
                            sw, sh, orientation, w, h, max_side,
                            crop.map(|c| format!("{},{} {}x{}", c.x, c.y, c.w, c.h)).unwrap_or_default()
                        ));
                        let (buf, dw, dh) = apply_orientation(buf, w, h, orientation);
                        crate::log::line(&format!(
                            "timing open={:?} dct total={:?}",
                            t_open,
                            t_all.elapsed()
                        ));
                        return Ok(Frame {
                            gen,
                            refine,
                            preview: false,
                            width: dw,
                            height: dh,
                            disp_w: if orientation >= 5 { sh } else { sw },
                            disp_h: if orientation >= 5 { sw } else { sh },
                            full_side: sw.max(sh),
                            has_alpha: alpha_capable(path) && has_alpha_px(&buf),
                            anim: None,
                            page,
                            pages: page_count,
                            crop: None,
                            pixels: buf,
                        });
                    }
                }
            }
        }

        // CMYK：同样让解码器直接出目标尺寸，再在缩小的图上做 ICC
        if is_cmyk {
            if let Ok(t) = frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>() {
                let (mut w, mut h) = (tw, th);
                let mut fmt = GUID_WICPixelFormat32bppCMYK;
                if t.GetClosestSize(&mut w, &mut h).is_ok()
                    && {
                        if w > tw + tw / 2 {
                            let (mut w2, mut h2) = (tw * 3 / 4, th * 3 / 4);
                            if t.GetClosestSize(&mut w2, &mut h2).is_ok() && w2 > 0 && w2 < w {
                                w = w2;
                                h = h2;
                            }
                        }
                        true
                    }
                    && t.GetClosestPixelFormat(&mut fmt).is_ok()
                    && fmt == GUID_WICPixelFormat32bppCMYK
                    && w > 0
                    && h > 0
                {
                    let stride = w * 4;
                    let mut raw = vec![0u8; (stride * h) as usize];
                    if t.CopyPixels(
                        std::ptr::null(),
                        w,
                        h,
                        &fmt,
                        windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                        stride,
                        &mut raw,
                    )
                    .is_ok()
                    {
                        crate::log::line(&format!(
                            "decode CMYK dct src={}x{} -> {}x{}",
                            sw, sh, w, h
                        ));
                        match cmyk_to_bgra(icc.as_deref(), raw, w, h) {
                            Ok(out) => {
                                let (buf, dw, dh) = apply_orientation(out, w, h, orientation);
                                crate::log::line(&format!(
                                    "timing open={:?} dct total={:?}",
                                    t_open,
                                    t_all.elapsed()
                                ));
                                return Ok(Frame {
                                    gen,
                                    refine,
                                    preview: false,
                                    width: dw,
                                    height: dh,
                                    disp_w: if orientation >= 5 { sh } else { sw },
                                    disp_h: if orientation >= 5 { sw } else { sh },
                                    full_side: sw.max(sh),
                                    has_alpha: false,
                                    anim: None,
                                    page,
                                    pages: page_count,
                                    crop: None,
                                    pixels: buf,
                                });
                            }
                            Err(e) => crate::log::line(&format!("cmyk dct icc failed: {e}")),
                        }
                    }
                }
            }
        }

        let t_scale = t_all.elapsed();
        crate::log::line(&format!(
            "decode src={}x{} orient={} scale={:.4} out={}x{} max={}",
            sw, sh, orientation, scale, tw, th, max_side
        ));

        let stride = tw * 4;
        let mut buf = vec![0u8; (stride * th) as usize];

        if is_cmyk {
            let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
            scaler
                .Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                .map_err(|e| format!("{}: {e}", t("缩放失败", "Scale failed")))?;
            let stride = tw * 4;
            let mut raw = vec![0u8; (stride * th) as usize];
            if scaler.CopyPixels(std::ptr::null(), stride, &mut raw).is_err() {
                return Err(t("读取 CMYK 像素失败", "CMYK pixel read failed").into());
            }
            match cmyk_to_bgra(icc.as_deref(), raw, tw, th) {
                Ok(v) => buf = v,
                Err(e) => {
                    crate::log::line(&format!("cmyk transform failed: {e}"));
                    let converter = factory.CreateFormatConverter().map_err(|e| e.to_string())?;
                    converter
                        .Initialize(
                            &scaler,
                            &GUID_WICPixelFormat32bppPBGRA,
                            WICBitmapDitherTypeNone,
                            None,
                            0.0,
                            Default::default(),
                        )
                        .map_err(|e| format!("{}: {e}", t("像素格式转换失败", "Pixel format conversion failed")))?;
                    converter
                        .CopyPixels(std::ptr::null(), stride, &mut buf)
                        .map_err(|e| format!("{}: {e}", t("读取像素失败", "Pixel read failed")))?;
                }
            }
        } else {
            // 有裁剪先裁源矩形，再按目标尺寸缩放；尺寸没变就不多拷一次。
            let source: IWICBitmapSource = if let Some(c) = crop {
                let clipper = factory.CreateBitmapClipper().map_err(|e| e.to_string())?;
                let rect = WICRect {
                    X: c.x as i32,
                    Y: c.y as i32,
                    Width: c.w as i32,
                    Height: c.h as i32,
                };
                clipper
                    .Initialize(&frame, &rect)
                    .map_err(|e| format!("{}: {e}", t("裁剪失败", "Crop failed")))?;
                if tw == c.w && th == c.h {
                    clipper.cast::<IWICBitmapSource>().map_err(|e| e.to_string())?
                } else {
                    let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
                    scaler
                        .Initialize(&clipper, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                        .map_err(|e| format!("{}: {e}", t("缩放失败", "Scale failed")))?;
                    scaler.cast::<IWICBitmapSource>().map_err(|e| e.to_string())?
                }
            } else if tw == sw && th == sh {
                frame.cast::<IWICBitmapSource>().map_err(|e| e.to_string())?
            } else {
                let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
                scaler
                    .Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                    .map_err(|e| format!("{}: {e}", t("缩放失败", "Scale failed")))?;
                scaler
                    .cast::<IWICBitmapSource>()
                    .map_err(|e| e.to_string())?
            };
            let converter = factory.CreateFormatConverter().map_err(|e| e.to_string())?;
            converter
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    Default::default(),
                )
                .map_err(|e| format!("{}: {e}", t("像素格式转换失败", "Pixel format conversion failed")))?;
            converter
                .CopyPixels(std::ptr::null(), stride, &mut buf)
                .map_err(|e| format!("{}: {e}", t("读取像素失败", "Pixel read failed")))?;
        }
        let t_copy = t_all.elapsed();

        // 自己处理方向：WIC 的 FlipRotator 在部分大图上会把进程打崩
        let (buf, dw, dh) = apply_orientation(buf, tw, th, orientation);
        crate::log::line(&format!(
            "timing open={:?} scale_setup={:?} copy={:?} orient={:?} total={:?}",
            t_open,
            t_scale - t_open,
            t_copy - t_scale,
            t_all.elapsed() - t_copy,
            t_all.elapsed()
        ));
        Ok(Frame {
            gen,
            refine,
            preview: false,
            width: dw,
            height: dh,
            disp_w: if orientation >= 5 { sh } else { sw },
            disp_h: if orientation >= 5 { sw } else { sh },
            full_side: sw.max(sh),
            has_alpha: alpha_capable(path) && has_alpha_px(&buf),
            anim: None,
            page,
            pages: page_count,
            crop: None,
            pixels: buf,
        })
    }
}


/// CMYK -> sRGB。用 lcms2，和 ImageMagick 同一个引擎。
pub(crate) fn cmyk_to_bgra(embedded: Option<&[u8]>, raw: Vec<u8>, _w: u32, _h: u32) -> Result<Vec<u8>, String> {
    let profile_bytes = match embedded {
        Some(b) => b.to_vec(),
        None => {
            let path = system_cmyk_profile().ok_or("找不到 CMYK profile")?;
            std::fs::read(&path).map_err(|e| format!("读取 profile 失败: {e}"))?
        }
    };
    let t0 = std::time::Instant::now();
    let src = lcms2::Profile::new_icc(&profile_bytes).map_err(|e| format!("profile 无效: {e}"))?;
    let dst = lcms2::Profile::new_srgb();
    let tr = lcms2::Transform::new(
        &src,
        lcms2::PixelFormat::CMYK_8,
        &dst,
        lcms2::PixelFormat::BGRA_8,
        lcms2::Intent::Perceptual,
    )
    .map_err(|e| format!("建立色彩转换失败: {e}"))?;

    let t1 = std::time::Instant::now();
    let mut out = vec![0u8; raw.len()];
    tr.transform_pixels(&raw, &mut out);
    crate::log::line(&format!(
        "lcms profile={:?} transform={:?}",
        t1 - t0,
        t1.elapsed()
    ));
    // lcms 输出的 alpha 未定义，统一置为不透明
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Ok(out)
}

fn system_cmyk_profile() -> Option<std::path::PathBuf> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let dir = std::path::Path::new(&root)
        .join("System32")
        .join("spool")
        .join("drivers")
        .join("color");
    let mut best: Option<std::path::PathBuf> = None;
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let p = entry.path();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "icm" && ext != "icc" {
            continue;
        }
        let mut head = [0u8; 40];
        if std::fs::File::open(&p)
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
            .is_err()
        {
            continue;
        }
        if &head[16..20] != b"CMYK" {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.contains("swop") || name.contains("fogra") || name.contains("coated") {
            return Some(p);
        }
        best = Some(p);
    }
    best
}

/// 有些编码器（例如微信导出）把 JPEG 组件 ID 写成 0/1/2，
/// WIC 会因此跳过 YCbCr 转换，画面变暗发绿。这里把 ID 改回 1/2/3。
/// 把源像素按 EXIF 方向转成显示方向。像素格式是 4 字节 BGRA。
pub(crate) fn apply_orientation(src: Vec<u8>, w: u32, h: u32, orientation: u16) -> (Vec<u8>, u32, u32) {
    if orientation <= 1 || orientation > 8 {
        return (src, w, h);
    }

    let (dw, dh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut dst = vec![0u8; src.len()];
    let (sw, sh) = (w as usize, h as usize);
    let dwu = dw as usize;

    for y in 0..sh {
        for x in 0..sw {
            let (dx, dy) = match orientation {
                2 => (sw - 1 - x, y),
                3 => (sw - 1 - x, sh - 1 - y),
                4 => (x, sh - 1 - y),
                5 => (y, x),
                6 => (sh - 1 - y, x),
                7 => (sh - 1 - y, sw - 1 - x),
                8 => (y, sw - 1 - x),
                _ => (x, y),
            };
            let si = (y * sw + x) * 4;
            let di = (dy * dwu + dx) * 4;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }

    (dst, dw, dh)
}
