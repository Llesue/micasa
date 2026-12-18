//! 底部导航栏的缩略图线程。和主解码分开，避免大图阻塞缩略图。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

use windows::core::Interface;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppCMYK, GUID_WICPixelFormat32bppPBGRA,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_THUMB_READY: u32 = WM_APP + 2;

pub struct Thumb {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

enum Job {
    Load {
        gen: u64,
        path: PathBuf,
        target: u32,
    },
}

struct ThumbQueue {
    jobs: VecDeque<Job>,
    quit: bool,
}

pub struct ThumbWorker {
    queue: Arc<(Mutex<ThumbQueue>, Condvar)>,
    latest: Arc<AtomicU64>,
    pub events: Receiver<Thumb>,
}

impl ThumbWorker {
    pub fn spawn(hwnd: HWND, gen: u64) -> Self {
        let (evt_tx, evt_rx) = channel::<Thumb>();
        let latest = Arc::new(AtomicU64::new(gen));
        let latest_for_worker = latest.clone();
        let hwnd_raw = hwnd.0 as isize;
        let queue = Arc::new((
            Mutex::new(ThumbQueue {
                jobs: VecDeque::new(),
                quit: false,
            }),
            Condvar::new(),
        ));
        let queue_for_worker = queue.clone();

        std::thread::Builder::new()
            .name("wic-thumbs".into())
            .spawn(move || {
                crate::threading::background_current(true, true);
                let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                worker(hwnd, evt_tx, queue_for_worker, latest_for_worker);
            })
            .expect("spawn thumb thread");

        Self {
            queue,
            latest,
            events: evt_rx,
        }
    }

    pub fn set_gen(&self, gen: u64) {
        self.latest.store(gen, Ordering::SeqCst);
        // 切图/换目录时清掉旧代缩略图任务，防止快速翻页积压。
        let (lock, _) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.retain(|j| match j {
            Job::Load { gen: g, .. } => *g == gen,
        });
    }

    pub fn request(&self, gen: u64, path: PathBuf, target: u32) {
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if q.jobs.iter().any(|j| matches!(j, Job::Load { path: p, .. } if p == &path)) {
            return;
        }
        q.jobs.push_back(Job::Load { gen, path, target });
        // 有界队列：丢弃最旧的待处理项。
        const MAX_PENDING: usize = 128;
        while q.jobs.len() > MAX_PENDING {
            q.jobs.pop_front();
        }
        cv.notify_one();
    }
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.quit = true;
        cv.notify_one();
    }
}

fn worker(
    hwnd: HWND,
    tx: Sender<Thumb>,
    queue: Arc<(Mutex<ThumbQueue>, Condvar)>,
    latest: Arc<AtomicU64>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let factory: IWICImagingFactory =
        match unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) } {
            Ok(f) => f,
            Err(e) => {
                crate::log::line(&format!("thumb factory failed: {e}"));
                return;
            }
        };

    loop {
        let job = {
            let (lock, cv) = &*queue;
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if q.quit {
                    return;
                }
                if let Some(job) = q.jobs.pop_front() {
                    break job;
                }
                q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        match job {
            Job::Load { gen, path, target } => {
                if latest.load(Ordering::SeqCst) != gen {
                    continue;
                }
                match decode_thumb(&factory, &path, target) {
                    Ok(thumb) => {
                        let _ = tx.send(thumb);
                        unsafe {
                            let _ = PostMessageW(Some(hwnd), WM_THUMB_READY, WPARAM(0), LPARAM(0));
                        }
                    }
                    Err(e) => {
                        crate::log::line(&format!("thumb failed {}: {e}", path.display()));
                        // 失败也让 UI 知道，避免一直占位
                        let _ = tx.send(Thumb {
                            path,
                            width: 0,
                            height: 0,
                            pixels: Vec::new(),
                        });
                        unsafe {
                            let _ = PostMessageW(Some(hwnd), WM_THUMB_READY, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
        }
    }
}

fn decode_thumb(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
    target: u32,
) -> Result<Thumb, String> {
    let target = target.clamp(64, 512);

    // 1) 优先用文件内嵌缩略图。JPEG/CR2/RAW 预览通常自带 160 px，
    //    比整图缩放便宜一个数量级。
    let opened = crate::decode::open_decoder(factory, path).ok();
    if let Some(opened) = &opened {
        unsafe {
            if let Ok(frame) = opened.decoder.GetFrame(0) {
                if let Ok(thumb) = frame.GetThumbnail() {
                    let mut tw = 0u32;
                    let mut th = 0u32;
                    let _ = thumb.GetSize(&mut tw, &mut th);
                    let cmyk = thumb
                        .GetPixelFormat()
                        .map(|g| g == GUID_WICPixelFormat32bppCMYK)
                        .unwrap_or(false);
                    if tw > 0 && th > 0 && !cmyk {
                        if let Ok(converter) = factory.CreateFormatConverter() {
                            if converter
                                .Initialize(
                                    &thumb,
                                    &GUID_WICPixelFormat32bppPBGRA,
                                    windows::Win32::Graphics::Imaging::WICBitmapDitherTypeNone,
                                    None,
                                    0.0,
                                    Default::default(),
                                )
                                .is_ok()
                            {
                                let stride = tw * 4;
                                let mut buf = crate::bufpool::acquire((stride * th) as usize);
                                if converter
                                    .CopyPixels(std::ptr::null(), stride, &mut buf)
                                    .is_ok()
                                {
                                    let orientation = if crate::raw::is_raw(path) {
                                        crate::raw::orientation(path)
                                    } else {
                                        crate::files::exif_orientation(path)
                                    };
                                    let (buf, w, h) =
                                        crate::decode::apply_orientation(buf, tw, th, orientation);
                                    let (mut buf, w, h) = box_down(buf, w, h, target);
                                    round_thumb(&mut buf, w, h);
                                    return Ok(Thumb {
                                        path: path.to_path_buf(),
                                        width: w,
                                        height: h,
                                        pixels: buf,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2) Explorer 已经缓存过的缩略图，方向/裁切由 Shell 处理好了。
    if let Some(t) = crate::shellthumb::cached(path, (target * 2).clamp(96, 1024)) {
        let (mut buf, w, h) = box_down(t.pixels, t.width, t.height, target);
        round_thumb(&mut buf, w, h);
        return Ok(Thumb {
            path: path.to_path_buf(),
            width: w,
            height: h,
            pixels: buf,
        });
    }

    let opened = match opened {
        Some(o) => o,
        None => return Err("打开失败".into()),
    };
    unsafe {
        let decoder = &opened.decoder;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("读取帧失败: {e}"))?;
        let mut sw = 0u32;
        let mut sh = 0u32;
        let _ = frame.GetSize(&mut sw, &mut sh);
        if sw == 0 || sh == 0 {
            return Err("尺寸为 0".into());
        }
        let orientation = if crate::raw::is_raw(path) {
            crate::raw::orientation(path)
        } else {
            crate::files::exif_orientation(path)
        };
        let is_cmyk = frame
            .GetPixelFormat()
            .map(|g| g == GUID_WICPixelFormat32bppCMYK)
            .unwrap_or(false);

        // 目标尺寸按长边等比
        let scale = target as f64 / sw.max(sh) as f64;
        let tw = ((sw as f64 * scale).round() as u32).max(1);
        let th = ((sh as f64 * scale).round() as u32).max(1);

        // CMYK 走和主图相同的 lcms 转换，避免 WIC 自带转换明显偏色
        if is_cmyk {
            if let Ok(t) =
                frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>()
            {
                let (mut w, mut h) = (tw, th);
                if t.GetClosestSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 {
                    let stride = w * 4;
                    let mut raw = crate::bufpool::acquire((stride * h) as usize);
                    if t.CopyPixels(
                        std::ptr::null(),
                        w,
                        h,
                        &GUID_WICPixelFormat32bppCMYK,
                        windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                        stride,
                        &mut raw,
                    )
                    .is_ok()
                    {
                        let icc = crate::decode::extract_icc(path);
                        if let Ok(out) = crate::decode::cmyk_to_bgra(icc.as_deref(), &raw, w, h) {
                            let (buf, dw, dh) =
                                crate::decode::apply_orientation(out, w, h, orientation);
                            let (mut buf, dw, dh) = box_down(buf, dw, dh, target);
                            round_thumb(&mut buf, dw, dh);
                            return Ok(Thumb {
                                path: path.to_path_buf(),
                                width: dw,
                                height: dh,
                                pixels: buf,
                            });
                        }
                    }
                }
            }
        }

        let mut got = None;
        // JPEG 走 DCT 分级，1/8 通常约 680px，再在 CPU 上缩到 160
        if let Ok(t) = frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>()
        {
            let (mut w, mut h) = (tw, th);
            if t.GetClosestSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 {
                let stride = w * 4;
                let mut buf = crate::bufpool::acquire((stride * h) as usize);
                if t.CopyPixels(
                    std::ptr::null(),
                    w,
                    h,
                    &GUID_WICPixelFormat32bppPBGRA,
                    windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                    stride,
                    &mut buf,
                )
                .is_ok()
                {
                    got = Some((buf, w, h));
                }
            }
        }

        let (buf, w, h) = match got {
            Some(v) => v,
            None => {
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
                    .map_err(|e| format!("转换失败: {e}"))?;
                let stride = tw * 4;
                let mut buf = crate::bufpool::acquire((stride * th) as usize);
                converter
                    .CopyPixels(std::ptr::null(), stride, &mut buf)
                    .map_err(|e| format!("读取像素失败: {e}"))?;
                (buf, tw, th)
            }
        };

        let (buf, w, h) = crate::decode::apply_orientation(buf, w, h, orientation);
        let (mut buf, w, h) = box_down(buf, w, h, target);
        round_thumb(&mut buf, w, h);
        Ok(Thumb {
            path: path.to_path_buf(),
            width: w,
            height: h,
            pixels: buf,
        })
    }
}

/// 把缩略图四角切圆。像素是预乘 BGRA，切掉的部分连 RGB 一起清零。
fn round_thumb(buf: &mut [u8], w: u32, h: u32) {
    if w < 8 || h < 8 {
        return;
    }
    let r = (w.min(h) / 16).clamp(4, 10);
    let r2 = (r * r) as i64;
    for y in 0..h {
        for x in 0..w {
            let cx = if x < r {
                r - x
            } else if x >= w - r {
                x - (w - r - 1)
            } else {
                0
            } as i64;
            let cy = if y < r {
                r - y
            } else if y >= h - r {
                y - (h - r - 1)
            } else {
                0
            } as i64;
            if cx * cx + cy * cy > r2 {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].fill(0);
            }
        }
    }
}

/// 简单盒式缩小。缩略图只用于导航，质量够用，速度比重新走 WIC 快。
fn box_down(src: Vec<u8>, w: u32, h: u32, target: u32) -> (Vec<u8>, u32, u32) {
    if w.max(h) <= target || w == 0 || h == 0 {
        return (src, w, h);
    }
    let scale = target as f64 / w.max(h) as f64;
    let dw = ((w as f64 * scale).round() as u32).max(1);
    let dh = ((h as f64 * scale).round() as u32).max(1);
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    for dy in 0..dh {
        let y0 = (dy as u64 * h as u64 / dh as u64) as u32;
        let y1 = (((dy + 1) as u64 * h as u64 / dh as u64) as u32).max(y0 + 1);
        for dx in 0..dw {
            let x0 = (dx as u64 * w as u64 / dw as u64) as u32;
            let x1 = (((dx + 1) as u64 * w as u64 / dw as u64) as u32).max(x0 + 1);
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let si = ((y * w + x) * 4) as usize;
                    acc[0] += src[si] as u32;
                    acc[1] += src[si + 1] as u32;
                    acc[2] += src[si + 2] as u32;
                    acc[3] += src[si + 3] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let di = ((dy * dw + dx) * 4) as usize;
            dst[di] = (acc[0] / n) as u8;
            dst[di + 1] = (acc[1] / n) as u8;
            dst[di + 2] = (acc[2] / n) as u8;
            dst[di + 3] = (acc[3] / n) as u8;
        }
    }
    (dst, dw, dh)
}
