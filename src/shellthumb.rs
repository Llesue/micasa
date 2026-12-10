//! Windows Shell 缩略图缓存。
//!
//! 只走公开的 IShellItemImageFactory，并且带 INCACHEONLY：命中就是毫秒级，
//! 未命中立刻失败，不会触发 Explorer 重新生成缩略图，也不直接读 thumbcache 数据库。

use std::path::Path;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
    SIIGBF_INCACHEONLY, SIIGBF_THUMBNAILONLY,
};

pub struct ShellThumb {
    pub width: u32,
    pub height: u32,
    /// 预乘 BGRA
    pub pixels: Vec<u8>,
}

/// 只读取 Shell 已经缓存的缩略图。没有缓存返回 None。
pub fn cached(path: &Path, size: u32) -> Option<ShellThumb> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let item =
            SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None).ok()?;
        let factory: IShellItemImageFactory = item.cast().ok()?;
        // Explorer 可能只缓存了 256/128 的缩略图；BIGGERSIZEOK 不会把
        // 小图降级给大请求，所以必须自己逐级回退。
        let mut sizes = vec![size.clamp(32, 1024), 512, 256, 128, 64];
        sizes.dedup();
        for size in sizes {
            let Ok(hbmp) = factory.GetImage(
                SIZE { cx: size as i32, cy: size as i32 },
                SIIGBF_INCACHEONLY | SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            ) else {
                continue;
            };
            let out = hbitmap_to_bgra(hbmp);
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            if out.is_some() {
                return out;
            }
        }
        None
    }
}

unsafe fn hbitmap_to_bgra(hbmp: HBITMAP) -> Option<ShellThumb> {
    let mut bm = BITMAP::default();
    if unsafe {
        GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut core::ffi::c_void),
        )
    } == 0
    {
        return None;
    }
    let w = bm.bmWidth.max(1) as u32;
    let h = bm.bmHeight.max(1) as u32;
    if w > 4096 || h > 4096 {
        return None;
    }
    // GetDIBits 要求位图没有选进 DC，所以这里只建一个兼容 DC。
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w as i32;
    bmi.bmiHeader.biHeight = -(h as i32);
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let got = unsafe {
        GetDIBits(
            dc,
            hbmp,
            0,
            h,
            Some(pixels.as_mut_ptr() as *mut core::ffi::c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    unsafe {
        let _ = DeleteDC(dc);
    }
    if got == 0 {
        return None;
    }

    // 有些 Shell 处理器返回 alpha 全 0 的 DIB；这时按不透明处理。
    let any_alpha = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    for p in pixels.as_chunks_mut::<4>().0 {
        if !any_alpha {
            p[3] = 255;
        } else if p[3] != 255 {
            let a = p[3] as u32;
            p[0] = ((p[0] as u32 * a) / 255) as u8;
            p[1] = ((p[1] as u32 * a) / 255) as u8;
            p[2] = ((p[2] as u32 * a) / 255) as u8;
        }
    }
    Some(ShellThumb {
        width: w,
        height: h,
        pixels,
    })
}
