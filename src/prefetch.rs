//! 左右邻居轻量预览预取（自动、无设置开关）。
//! 只解码长边约 1024 的低清图，CPU 缓存最多 2 张（≤~8MB），低优先级后台线程；
//! 当前图稳定空闲后才调度，交互/切图/低内存时立即可抢占或丢弃。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

use windows::core::Interface;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSourceTransform,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

#[derive(Clone)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub disp_w: u32,
    pub disp_h: u32,
    pub full_side: u32,
    pub has_alpha: bool,
    pub rotate: crate::rotate::Support,
    pub pixels: Arc<Vec<u8>>,
}

struct Job {
    paths: Vec<PathBuf>,
}

struct State {
    pending: Option<Job>,
    cache: VecDeque<(PathBuf, u64, u64, Preview)>,
    paused: bool,
    quit: bool,
}

pub struct PrefetchWorker {
    shared: Arc<(Mutex<State>, Condvar)>,
    _events: Receiver<()>,
}

pub fn memory_available() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut m = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            m.ullAvailPhys
        } else {
            u64::MAX
        }
    }
}

pub fn memory_low() -> bool {
    memory_available() < 512 * 1024 * 1024
}

fn skip_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if crate::raw::is_raw(path) {
        return true;
    }
    if matches!(ext.as_str(), "svg" | "svgz" | "gif" | "tif" | "tiff" | "webp" | "heic" | "heif" | "avif") {
        return true;
    }
    if matches!(ext.as_str(), "png" | "apng") && crate::apng::is_apng(path) {
        return true;
    }
    let big_png = matches!(ext.as_str(), "png" | "bmp") && std::fs::metadata(path).map(|m| m.len() > 80 * 1024 * 1024).unwrap_or(false);
    big_png
}

impl PrefetchWorker {
    pub fn spawn() -> Self {
        let (tx, rx) = channel::<()>();
        let shared = Arc::new((
            Mutex::new(State {
                pending: None,
                cache: VecDeque::new(),
                paused: false,
                quit: false,
            }),
            Condvar::new(),
        ));
        let shared_for_worker = shared.clone();
        std::thread::Builder::new()
            .name("neighbor-prefetch".into())
            .spawn(move || {
                crate::threading::background_current(true, true);
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let factory: IWICImagingFactory = match unsafe {
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                } {
                    Ok(f) => f,
                    Err(_) => return,
                };
                loop {
                    let job = {
                        let (lock, cv) = &*shared_for_worker;
                        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if g.quit {
                                return;
                            }
                            if !g.paused {
                                if let Some(job) = g.pending.take() {
                                    break job;
                                }
                            }
                            g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    for path in job.paths {
                        if memory_low() {
                            continue;
                        }
                        let (len, mtime) = match crate::probe::stamp(&path) {
                            Some(v) => v,
                            None => continue,
                        };
                        {
                            let (lock, cv) = &*shared_for_worker;
                            let g = lock.lock().unwrap_or_else(|e| e.into_inner());
                            if g.quit || g.paused || g.pending.is_some() {
                                break;
                            }
                            let _ = cv;
                        }
                        let Ok(p) = build_preview(&factory, &path, len, mtime) else {
                            continue;
                        };
                        let (lock, cv) = &*shared_for_worker;
                        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if g.quit || g.paused {
                            break;
                        }
                        if g.pending.is_some() {
                            break;
                        }
                        g.cache.retain(|(p, l, m, _)| !(p == &path && *l == len && *m == mtime));
                        g.cache.push_back((path.clone(), len, mtime, p));
                        while g.cache.len() > 2 {
                            g.cache.pop_front();
                        }
                        let _ = tx.send(());
                        cv.notify_all();
                    }
                }
            })
            .ok();
        Self {
            shared,
            _events: rx,
        }
    }

    pub fn request(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if g.paused {
            return;
        }
        g.pending = Some(Job { paths });
        cv.notify_one();
    }

    pub fn lookup(&self, path: &Path) -> Option<Preview> {
        let (len, mtime) = crate::probe::stamp(path)?;
        let (lock, _) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if g.paused {
            return None;
        }
        let pos = g.cache.iter().position(|(p, l, m, _)| p == path && *l == len && *m == mtime)?;
        let e = g.cache.remove(pos)?;
        let p = e.3.clone();
        g.cache.push_back(e);
        Some(p)
    }

    pub fn invalidate(&self, path: &Path) {
        let (lock, _) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.cache.retain(|(p, _, _, _)| p != path);
    }

    pub fn clear(&self) {
        let (lock, _) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.pending = None;
        g.cache.clear();
    }

    pub fn set_paused(&self, paused: bool) {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.paused = paused;
        if paused {
            g.pending = None;
            g.cache.clear();
        } else {
            cv.notify_all();
        }
    }
}

fn build_preview(
    factory: &IWICImagingFactory,
    path: &Path,
    len: u64,
    mtime: u64,
) -> Result<Preview, String> {
    let _ = (len, mtime);
    if skip_path(path) {
        return Err("skip".into());
    }
    let opened = crate::decode::open_decoder(factory, path)?;
    unsafe {
        let pages = opened.decoder.GetFrameCount().unwrap_or(1);
        if pages > 1 {
            return Err("multipage".into());
        }
        let frame = opened.decoder.GetFrame(0).map_err(|e| e.to_string())?;
        let mut sw = 0u32;
        let mut sh = 0u32;
        frame.GetSize(&mut sw, &mut sh).map_err(|e| e.to_string())?;
        if sw == 0 || sh == 0 {
            return Err("empty".into());
        }
        let target = 1024u32;
        let scale = (target as f64 / sw.max(sh) as f64).min(1.0);
        let tw = ((sw as f64 * scale).round() as u32).max(1);
        let th = ((sh as f64 * scale).round() as u32).max(1);
        let mut buf: Option<Vec<u8>> = None;
        let mut bw = tw;
        let mut bh = th;
        if let Ok(t) = frame.cast::<IWICBitmapSourceTransform>() {
            let (mut w, mut h) = (tw, th);
            if t.GetClosestSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 {
                // 避免为了接近目标尺寸解全图；JPEG 可给 1/8 等档位。
                if w as u64 * h as u64 > tw as u64 * th as u64 * 2 {
                    let (mut w2, mut h2) = (tw * 3 / 4, th * 3 / 4);
                    if t.GetClosestSize(&mut w2, &mut h2).is_ok() && w2 > 0 && w2 < w {
                        w = w2;
                        h = h2;
                    }
                }
                let stride = w * 4;
                let mut out = vec![0u8; (stride * h) as usize];
                if t.CopyPixels(
                    std::ptr::null(),
                    w,
                    h,
                    &GUID_WICPixelFormat32bppPBGRA,
                    windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                    stride,
                    &mut out,
                )
                .is_ok()
                {
                    bw = w;
                    bh = h;
                    buf = Some(out);
                }
            }
        }
        if buf.is_none() {
            let source = frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSource>().map_err(|e| e.to_string())?;
            let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
            scaler
                .Initialize(&source, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                .map_err(|e| e.to_string())?;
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
                .map_err(|e| e.to_string())?;
            let stride = tw * 4;
            let mut out = vec![0u8; (stride * th) as usize];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut out)
                .map_err(|e| e.to_string())?;
            bw = tw;
            bh = th;
            buf = Some(out);
        }
        let buf = buf.unwrap();
        let orientation = crate::files::exif_orientation(path);
        let has_alpha = {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            matches!(ext.as_str(), "png" | "webp" | "bmp")
                && buf.as_chunks::<4>().0.iter().any(|p| p[3] != 255)
        };
        let (buf, ow, oh) = crate::decode::apply_orientation(buf, bw, bh, orientation);
        Ok(Preview {
            width: ow,
            height: oh,
            disp_w: if orientation >= 5 { sh } else { sw },
            disp_h: if orientation >= 5 { sw } else { sh },
            full_side: sw.max(sh),
            has_alpha,
            rotate: crate::rotate::probe(path),
            pixels: Arc::new(buf),
        })
    }
}
