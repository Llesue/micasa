//! 全屏背景：抓一张桌面快照，降到 1/8，做三次盒式模糊，再交给 D2D 放大铺满。
//!
//! 之所以用 CPU 而不是 D2D 的 GaussianBlur：1/8 尺寸下只有几十万像素，
//! CPU 三遍盒式模糊不到 1ms，还省掉一整套 effect 接口。

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};

pub struct Snapshot {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 抓取指定屏幕区域，返回降采样 + 模糊后的 BGRA 图像。
/// `blur` 为 0..1：0 不模糊（保留 8px 像素块），0.5 为两次半径 3 盒式模糊，1 为两次半径 6。
pub fn capture(rect: RECT, blur: f32) -> Option<Snapshot> {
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
        bmi.bmiHeader.biHeight = -height; // 自上而下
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
        let ok = BitBlt(mem, 0, 0, width, height, Some(screen), rect.left, rect.top, SRCCOPY).is_ok();

        // DIB 的内存在 DeleteObject 之前一直有效，必须先拷贝/处理再释放
        let reduced = if ok && !bits.is_null() {
            let src = std::slice::from_raw_parts(bits as *const u8, (width * height * 4) as usize);
            let radius = (blur.clamp(0.0, 1.0) * 6.0).round() as i32;
            Some(downscale(src, width as usize, height as usize, 8, radius))
        } else {
            None
        };

        SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);

        reduced
    }
}

fn downscale(src: &[u8], w: usize, h: usize, factor: usize, radius: i32) -> Snapshot {
    let ow = (w / factor).max(1);
    let oh = (h / factor).max(1);
    let mut out = vec![0u8; ow * oh * 4];

    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0u32; 4];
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

    if radius > 0 {
        box_blur(&mut out, ow, oh, radius);
        box_blur(&mut out, ow, oh, radius);
    }

    Snapshot { width: ow as u32, height: oh as u32, pixels: out }
}

pub(crate) fn box_blur(buf: &mut [u8], w: usize, h: usize, radius: i32) {
    let mut tmp = buf.to_vec();

    // 横向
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

    // 纵向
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
