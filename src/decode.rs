//! WIC 解码线程。
//!
//! 约束：WIC 对象不跨线程。解码线程独占 factory 与解码器，
//! 只把 RGBA 像素回传给 UI 线程。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Imaging::{
    IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeHighQualityCubic, WICDecodeMetadataCacheOnDemand,
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::files;

pub const WM_FRAME_READY: u32 = WM_APP + 1;

#[derive(Clone, Debug)]
pub struct Frame {
    pub gen: u64,
    pub refine: bool,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug)]
pub enum Event {
    Frame(Frame),
    Error { gen: u64, message: String },
}

pub enum Job {
    Open { path: PathBuf, gen: u64, max_side: u32 },
    Refine { path: PathBuf, gen: u64, max_side: u32 },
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

    pub fn request(&self, path: PathBuf, gen: u64, max_side: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        let _ = self.tx.send(Job::Open { path, gen, max_side });
    }

    /// 同一个文件换分辨率重新解码（放大后的精修）
    pub fn refine(&self, path: PathBuf, gen: u64, max_side: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        let _ = self.tx.send(Job::Refine { path, gen, max_side });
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
            let _ = tx.send(Event::Error { gen: 0, message: format!("WIC 初始化失败: {e}") });
            return;
        }
    };

    while let Ok(job) = rx.recv() {
        let (path, gen, max_side, refine) = match job {
            Job::Open { path, gen, max_side } => (path, gen, max_side, false),
            Job::Refine { path, gen, max_side } => (path, gen, max_side, true),
            Job::Quit => break,
        };

        if latest.load(Ordering::SeqCst) != gen {
            continue;
        }

        match decode_one(&factory, &path, gen, max_side, refine) {
            Ok(frame) => {
                if latest.load(Ordering::SeqCst) == gen {
                    let _ = tx.send(Event::Frame(frame));
                }
            }
            Err(message) => {
                if latest.load(Ordering::SeqCst) == gen {
                    let _ = tx.send(Event::Error { gen, message });
                }
            }
        }

        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_FRAME_READY, Default::default(), Default::default());
        }
    }
}

fn decode_one(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
    gen: u64,
    max_side: u32,
    refine: bool,
) -> std::result::Result<Frame, String> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let decoder = factory
            .CreateDecoderFromFilename(
                windows::core::PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| format!("打开失败: {e}"))?;

        let frame = decoder.GetFrame(0).map_err(|e| format!("读取帧失败: {e}"))?;

        let mut sw = 0u32;
        let mut sh = 0u32;
        let _ = frame.GetSize(&mut sw, &mut sh);
        if sw == 0 || sh == 0 {
            return Err("图像尺寸为 0".into());
        }

        let orientation = files::exif_orientation(path);
        let max_side = max_side.max(256);

        let scale = (max_side as f64 / sw.max(sh) as f64).min(1.0);
        let tw = ((sw as f64 * scale).round() as u32).max(1);
        let th = ((sh as f64 * scale).round() as u32).max(1);

        let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
        scaler
            .Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic)
            .map_err(|e| format!("缩放失败: {e}"))?;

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
            .map_err(|e| format!("像素格式转换失败: {e}"))?;

        crate::log::line(&format!(
            "decode src={}x{} orient={} scale={:.4} out={}x{} max={}",
            sw, sh, orientation, scale, tw, th, max_side
        ));
        let stride = tw * 4;
        let mut buf = vec![0u8; (stride * th) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut buf)
            .map_err(|e| format!("读取像素失败: {e}"))?;

        // 自己处理方向：WIC 的 FlipRotator 在部分大图上会把进程打崩
        let (buf, dw, dh) = apply_orientation(buf, tw, th, orientation);
        Ok(Frame { gen, refine, width: dw, height: dh, pixels: buf })
    }
}

/// 把源像素按 EXIF 方向转成显示方向。像素格式是 4 字节 BGRA。
fn apply_orientation(src: Vec<u8>, w: u32, h: u32, orientation: u16) -> (Vec<u8>, u32, u32) {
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
