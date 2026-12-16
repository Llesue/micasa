//! 毛玻璃背景：抓取虚拟桌面降到 1/8 作为底图，再按窗口矩形裁剪并做盒式模糊。
//!
//! 抓屏时不使用 SetWindowDisplayAffinity，而是保留底图中窗口所在矩形的旧像素
//! （启动时窗口尚未显示，之后每次刷新只更新窗口外的区域），这样既不会截到自己，
//! 也不会让窗口在屏幕上闪一帧。

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

const FACTOR: usize = 8;

pub struct Snapshot {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 用当前图像的已解码像素生成低分辨率模糊底图（图片模糊背景）。
/// `blur` 0..1：映射到旧的 15%..100% 强度（两次盒式模糊，半径 2..12）；固定压暗避免抢主图。
pub fn image_blur_snapshot(pixels: &[u8], w: u32, h: u32, blur: f32) -> Option<Snapshot> {
    if w == 0 || h == 0 || pixels.len() < (w as usize * h as usize * 4) {
        return None;
    }
    // 固定 192 px 长边，显示时再放大；比直接缩到几十像素更平滑，不会出色块。
    let max = 192u32;
    let scale = (max as f64 / w.max(h) as f64).min(1.0);
    let bw = ((w as f64 * scale).round() as u32).max(1);
    let bh = ((h as f64 * scale).round() as u32).max(1);
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    for y in 0..bh {
        let y0 = y as u64 * h as u64 / bh as u64;
        let y1 = ((y as u64 + 1) * h as u64 / bh as u64).max(y0 + 1);
        for x in 0..bw {
            let x0 = x as u64 * w as u64 / bw as u64;
            let x1 = ((x as u64 + 1) * w as u64 / bw as u64).max(x0 + 1);
            let mut acc = [0u64; 3];
            let mut count = 0u64;
            // 每个目标像素取 4×4 个源采样点做平均，避免最近邻锯齿。
            for j in 0..4u64 {
                let sy = y0 + (y1 - y0) * j / 4;
                for i in 0..4u64 {
                    let sx = x0 + (x1 - x0) * i / 4;
                    let si = ((sy * w as u64 + sx) * 4) as usize;
                    let a = pixels[si + 3] as u32;
                    let bg = (255 - a) / 255;
                    acc[0] += (pixels[si + 2] as u32 + 20 * bg).min(255) as u64;
                    acc[1] += (pixels[si + 1] as u32 + 20 * bg).min(255) as u64;
                    acc[2] += (pixels[si] as u32 + 22 * bg).min(255) as u64;
                    count += 1;
                }
            }
            let count = count.max(1);
            let r = (acc[0] / count) as u8;
            let g = (acc[1] / count) as u8;
            let b = (acc[2] / count) as u8;
            let o = ((y * bw + x) * 4) as usize;
            buf[o] = b;
            buf[o + 1] = g;
            buf[o + 2] = r;
            buf[o + 3] = 255;
        }
    }
    // 滑块最低档（0%）对应旧的 15% 模糊强度，最高档保持旧 100%。
    let effective = 0.15 + 0.85 * blur.clamp(0.0, 1.0);
    let radius = (effective * 12.0).round() as i32;
    if radius > 0 {
        box_blur(&mut buf, bw as usize, bh as usize, radius);
        box_blur(&mut buf, bw as usize, bh as usize, radius);
    }
    for px in buf.as_chunks_mut::<4>().0 {
        px[0] = (px[0] as u32 * 55 / 100) as u8;
        px[1] = (px[1] as u32 * 55 / 100) as u8;
        px[2] = (px[2] as u32 * 55 / 100) as u8;
    }
    Some(Snapshot {
        width: bw,
        height: bh,
        pixels: buf,
    })
}

struct Raw {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

/// 无窗口的整块虚拟桌面低分辨率底图。
pub struct Desk {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    pixels: Vec<u8>,
}

impl Desk {
    pub fn capture_screen() -> Option<Self> {
        let (vx, vy, vw, vh) = virtual_screen();
        let rect = RECT {
            left: vx,
            top: vy,
            right: vx + vw,
            bottom: vy + vh,
        };
        let raw = grab(rect)?;
        Some(Self {
            x: vx,
            y: vy,
            w: raw.width,
            h: raw.height,
            pixels: raw.pixels,
        })
    }

    /// 重新抓取桌面；`exclude` 范围内的像素保留旧底图，避免抓到自身窗口。
    pub fn refresh(&mut self, exclude: RECT) {
        let (vx, vy, vw, vh) = virtual_screen();
        if vx != self.x
            || vy != self.y
            || vw / FACTOR as i32 != self.w as i32
            || vh / FACTOR as i32 != self.h as i32
        {
            // 显示配置变了：先把旧底图按重叠区域贴过去，再补抓新桌面。
            let Some(old) = Desk::capture_screen() else {
                return;
            };
            let Some(mut merged) = self.remap_to(&old) else {
                return;
            };
            let Some(raw) = grab(RECT {
                left: vx,
                top: vy,
                right: vx + vw,
                bottom: vy + vh,
            }) else {
                return;
            };
            for y in 0..merged.h {
                let sy = merged.y + y as i32 * FACTOR as i32;
                for x in 0..merged.w {
                    let sx = merged.x + x as i32 * FACTOR as i32;
                    let cell = RECT {
                        left: sx,
                        top: sy,
                        right: sx + FACTOR as i32,
                        bottom: sy + FACTOR as i32,
                    };
                    if intersects(cell, exclude) {
                        continue;
                    }
                    if x < raw.width && y < raw.height {
                        let o = (y * merged.w + x) * 4;
                        let n = (y * raw.width + x) * 4;
                        merged.pixels[o..o + 4].copy_from_slice(&raw.pixels[n..n + 4]);
                    }
                }
            }
            *self = merged;
            return;
        }
        let Some(raw) = grab(RECT {
            left: vx,
            top: vy,
            right: vx + vw,
            bottom: vy + vh,
        }) else {
            return;
        };
        if raw.width != self.w || raw.height != self.h {
            return;
        }
        for y in 0..self.h {
            let sy = self.y + y as i32 * FACTOR as i32;
            for x in 0..self.w {
                let sx = self.x + x as i32 * FACTOR as i32;
                let cell = RECT {
                    left: sx,
                    top: sy,
                    right: sx + FACTOR as i32,
                    bottom: sy + FACTOR as i32,
                };
                if intersects(cell, exclude) {
                    continue;
                }
                let o = (y * self.w + x) * 4;
                self.pixels[o..o + 4].copy_from_slice(&raw.pixels[o..o + 4]);
            }
        }
    }

    fn remap_to(&self, new: &Desk) -> Option<Desk> {
        let mut pixels = new.pixels.clone();
        for y in 0..new.h {
            let sy = new.y + y as i32 * FACTOR as i32;
            for x in 0..new.w {
                let sx = new.x + x as i32 * FACTOR as i32;
                let osx = (sx - self.x).div_euclid(FACTOR as i32);
                let osy = (sy - self.y).div_euclid(FACTOR as i32);
                if osx < 0 || osy < 0 || osx >= self.w as i32 || osy >= self.h as i32 {
                    continue;
                }
                let o = (y * new.w + x) * 4;
                let n = (osy as usize * self.w + osx as usize) * 4;
                pixels[o..o + 4].copy_from_slice(&self.pixels[n..n + 4]);
            }
        }
        Some(Desk {
            x: new.x,
            y: new.y,
            w: new.w,
            h: new.h,
            pixels,
        })
    }

    /// 按屏幕矩形裁剪底图并应用模糊。`blur` 0..1：0 不模糊，0.5 为两次半径 3，1 为两次半径 6。
    pub fn snapshot_for(&self, rect: RECT, blur: f32) -> Option<Snapshot> {
        let rw = (rect.right - rect.left).max(1);
        let rh = (rect.bottom - rect.top).max(1);
        let ow = ((rw / FACTOR as i32).max(1)) as usize;
        let oh = ((rh / FACTOR as i32).max(1)) as usize;
        let mut out = vec![0u8; ow * oh * 4];
        for oy in 0..oh {
            let py = rect.top + oy as i32 * FACTOR as i32 + 4;
            let sy = ((py - self.y).div_euclid(FACTOR as i32))
                .clamp(0, self.h as i32 - 1) as usize;
            for ox in 0..ow {
                let px = rect.left + ox as i32 * FACTOR as i32 + 4;
                let sx = ((px - self.x).div_euclid(FACTOR as i32))
                    .clamp(0, self.w as i32 - 1) as usize;
                let src = (sy * self.w + sx) * 4;
                let dst = (oy * ow + ox) * 4;
                out[dst..dst + 4].copy_from_slice(&self.pixels[src..src + 4]);
            }
        }
        let radius = (blur.clamp(0.0, 1.0) * 6.0).round() as i32;
        if radius > 0 {
            box_blur(&mut out, ow, oh, radius);
            box_blur(&mut out, ow, oh, radius);
        }
        Some(Snapshot {
            width: ow as u32,
            height: oh as u32,
            pixels: out,
        })
    }
}

fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(64);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(64);
        (x, y, w, h)
    }
}

fn intersects(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn grab(rect: RECT) -> Option<Raw> {
    let width = (rect.right - rect.left).max(1);
    let height = (rect.bottom - rect.top).max(1);
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(Some(screen));
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
        let dib = match dib {
            Ok(d) => d,
            Err(_) => {
                let _ = DeleteDC(mem);
                ReleaseDC(None, screen);
                return None;
            }
        };

        let old = SelectObject(mem, dib.into());
        let ok = BitBlt(
            mem,
            0,
            0,
            width,
            height,
            Some(screen),
            rect.left,
            rect.top,
            SRCCOPY,
        )
        .is_ok();

        let raw = if ok && !bits.is_null() {
            let src = std::slice::from_raw_parts(bits as *const u8, (width * height * 4) as usize);
            Some(downscale(src, width as usize, height as usize, FACTOR))
        } else {
            None
        };

        SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        raw
    }
}

fn downscale(src: &[u8], w: usize, h: usize, factor: usize) -> Raw {
    let ow = (w / factor).max(1);
    let oh = (h / factor).max(1);
    let mut out = vec![0u8; ow * oh * 4];
    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            for dy in 0..factor {
                let y = oy * factor + dy;
                if y >= h {
                    break;
                }
                for dx in 0..factor {
                    let x = ox * factor + dx;
                    if x >= w {
                        break;
                    }
                    let i = (y * w + x) * 4;
                    acc[0] += src[i] as u32;
                    acc[1] += src[i + 1] as u32;
                    acc[2] += src[i + 2] as u32;
                    n += 1;
                }
            }
            let o = (oy * ow + ox) * 4;
            if n == 0 {
                continue;
            }
            out[o] = (acc[0] / n) as u8;
            out[o + 1] = (acc[1] / n) as u8;
            out[o + 2] = (acc[2] / n) as u8;
            out[o + 3] = 255;
        }
    }
    Raw {
        width: ow,
        height: oh,
        pixels: out,
    }
}

fn box_blur(buf: &mut [u8], w: usize, h: usize, radius: i32) {
    if radius <= 0 || w == 0 || h == 0 {
        return;
    }
    let r = radius as usize;
    let mut tmp = buf.to_vec();
    // 横向滑动窗口平均，O(w*h) 与半径无关。
    for y in 0..h {
        let row = y * w * 4;
        let mut sum = [0u32; 3];
        let mut count = 0u32;
        let add = |x: usize, sum: &mut [u32; 3], count: &mut u32| {
            let i = row + x * 4;
            sum[0] += buf[i] as u32;
            sum[1] += buf[i + 1] as u32;
            sum[2] += buf[i + 2] as u32;
            *count += 1;
        };
        let rem = |x: usize, sum: &mut [u32; 3], count: &mut u32| {
            let i = row + x * 4;
            sum[0] -= buf[i] as u32;
            sum[1] -= buf[i + 1] as u32;
            sum[2] -= buf[i + 2] as u32;
            *count -= 1;
        };
        for x in 0..w.min(r + 1) {
            add(x, &mut sum, &mut count);
        }
        for x in 0..w {
            if x + r < w {
                add(x + r, &mut sum, &mut count);
            }
            if x > r {
                rem(x - r - 1, &mut sum, &mut count);
            }
            let n = count.max(1);
            let o = row + x * 4;
            tmp[o] = (sum[0] / n) as u8;
            tmp[o + 1] = (sum[1] / n) as u8;
            tmp[o + 2] = (sum[2] / n) as u8;
            tmp[o + 3] = 255;
        }
    }
    // 纵向滑动窗口平均。
    for x in 0..w {
        let mut sum = [0u32; 3];
        let mut count = 0u32;
        for y in 0..h.min(r + 1) {
            let i = (y * w + x) * 4;
            sum[0] += tmp[i] as u32;
            sum[1] += tmp[i + 1] as u32;
            sum[2] += tmp[i + 2] as u32;
            count += 1;
        }
        for y in 0..h {
            if y + r < h {
                let i = ((y + r) * w + x) * 4;
                sum[0] += tmp[i] as u32;
                sum[1] += tmp[i + 1] as u32;
                sum[2] += tmp[i + 2] as u32;
                count += 1;
            }
            if y > r {
                let i = ((y - r - 1) * w + x) * 4;
                sum[0] -= tmp[i] as u32;
                sum[1] -= tmp[i + 1] as u32;
                sum[2] -= tmp[i + 2] as u32;
                count -= 1;
            }
            let n = count.max(1);
            let o = (y * w + x) * 4;
            buf[o] = (sum[0] / n) as u8;
            buf[o + 1] = (sum[1] / n) as u8;
            buf[o + 2] = (sum[2] / n) as u8;
            buf[o + 3] = 255;
        }
    }
}

/// 毛玻璃底图刷新 worker：后台抓屏/合并旧底图/裁剪模糊，UI 线程只上传结果。
/// 只保留最新请求，过期 generation 结果由 UI 丢弃。
pub struct GlassWorker {
    shared: std::sync::Arc<(
        std::sync::Mutex<GlassState>,
        std::sync::Condvar,
    )>,
    rx: std::sync::mpsc::Receiver<GlassResult>,
}

struct GlassRequest {
    gen: u64,
    exclude: RECT,
    client: RECT,
    blur: f32,
}

struct GlassState {
    pending: Option<GlassRequest>,
    quit: bool,
    last_done_gen: u64,
}

pub struct GlassResult {
    pub gen: u64,
    pub snapshot: Option<Snapshot>,
}

impl GlassWorker {
    pub fn spawn(hwnd_raw: isize, initial_desk: Option<Desk>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<GlassResult>();
        let shared = std::sync::Arc::new((
            std::sync::Mutex::new(GlassState {
                pending: None,
                quit: false,
                last_done_gen: 0,
            }),
            std::sync::Condvar::new(),
        ));
        let shared_w = shared.clone();
        std::thread::Builder::new()
            .name("glass-refresh".into())
            .spawn(move || {
                crate::threading::background_current(true, false);
                let mut desk = initial_desk;
                loop {
                    let req = {
                        let (lock, cv) = &*shared_w;
                        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if g.quit {
                                return;
                            }
                            if let Some(r) = g.pending.take() {
                                break r;
                            }
                            g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    if req.gen <= {
                        let (lock, _) = &*shared_w;
                        let g = lock.lock().unwrap_or_else(|e| e.into_inner());
                        g.last_done_gen
                    } {
                        continue;
                    }
                    if desk.is_none() {
                        let hwnd = windows::Win32::Foundation::HWND(
                            hwnd_raw as *mut core::ffi::c_void,
                        );
                        desk = crate::window::capture_desktop_excluding(hwnd);
                    }
                    let snap = if let Some(d) = desk.as_mut() {
                        d.refresh(req.exclude);
                        d.snapshot_for(req.client, req.blur)
                    } else {
                        None
                    };
                    {
                        let (lock, _) = &*shared_w;
                        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                        g.last_done_gen = req.gen;
                    }
                    let _ = tx.send(GlassResult {
                        gen: req.gen,
                        snapshot: snap,
                    });
                }
            })
            .ok();
        Self { shared, rx }
    }

    pub fn request(&self, gen: u64, exclude: RECT, client: RECT, blur: f32) {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        // 只保留最新请求；Worker 正在处理的旧请求完成后会被 generation 丢弃。
        if g.pending.as_ref().map(|p| p.gen < gen).unwrap_or(true) {
            g.pending = Some(GlassRequest {
                gen,
                exclude,
                client,
                blur,
            });
        }
        cv.notify_one();
    }

    pub fn try_recv(&self) -> Option<GlassResult> {
        self.rx.try_recv().ok()
    }
}
