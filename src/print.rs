//! GDI 打印：单张图片 / 多页 TIFF 的当前页。
//!
//! 打印对话框在 UI 线程；解码和 GDI 输出放工作线程，避免大图卡住窗口。

use std::path::PathBuf;
use std::sync::Mutex;

use windows::Win32::Foundation::{GlobalFree, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteDC, GetDeviceCaps, SetStretchBltMode, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC, HORZRES, SRCCOPY, VERTRES,
};
use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, PrintDlgW, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PRINTDLGW,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::i18n::t;
use crate::log;

pub const WM_PRINT_DONE: u32 = WM_APP + 4;

static STATUS: Mutex<Option<String>> = Mutex::new(None);

pub fn take_status() -> Option<String> {
    STATUS.lock().ok().and_then(|mut s| s.take())
}

fn set_status(text: String) {
    if let Ok(mut s) = STATUS.lock() {
        *s = Some(text);
    }
}

/// 打开系统打印对话框；用户确认后把打印任务交给工作线程。
/// 返回 Ok(true) 已开始打印，Ok(false) 用户取消。
pub fn request(hwnd: HWND, path: PathBuf, page: u32) -> Result<bool, String> {
    unsafe {
        let mut pd = PRINTDLGW {
            lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
            hwndOwner: hwnd,
            Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION,
            nFromPage: 1,
            nToPage: 1,
            nMinPage: 1,
            nMaxPage: 1,
            nCopies: 1,
            ..Default::default()
        };
        if !PrintDlgW(&mut pd).as_bool() {
            let err = CommDlgExtendedError();
            free_dialog(&pd);
            if err.0 == 0 {
                return Ok(false);
            }
            return Err(format!(
                "{}: {}",
                t("打印对话框失败", "Print dialog failed"),
                err.0
            ));
        }
        let hdc = pd.hDC;
        let copies = pd.nCopies.max(1) as u32;
        free_dialog(&pd);
        if hdc.is_invalid() {
            return Err(t("无法获取打印机画布", "Cannot get printer DC").into());
        }

        let raw = hdc.0 as isize;
        let hwnd_raw = hwnd.0 as isize;
        std::thread::Builder::new()
            .name("print".into())
            .spawn(move || {
                let hdc = HDC(raw as *mut core::ffi::c_void);
                let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let result = do_print(hdc, &path, page, copies);
                let _ = DeleteDC(hdc);
                let _ = PostMessageW(Some(hwnd), WM_PRINT_DONE, WPARAM(0), LPARAM(0));
                match result {
                    Ok(()) => set_status(t("已发送到打印机", "Sent to printer").into()),
                    Err(e) => {
                        log::line(&format!("print failed: {e}"));
                        set_status(format!("{}: {e}", t("打印失败", "Print failed")));
                    }
                }
            })
            .map_err(|e| {
                format!(
                    "{}: {e}",
                    t("无法启动打印线程", "Cannot start print thread")
                )
            })?;
        Ok(true)
    }
}

unsafe fn free_dialog(pd: &PRINTDLGW) {
    if !pd.hDevMode.is_invalid() {
        let _ = unsafe { GlobalFree(Some(pd.hDevMode)) };
    }
    if !pd.hDevNames.is_invalid() {
        let _ = unsafe { GlobalFree(Some(pd.hDevNames)) };
    }
}

unsafe fn do_print(hdc: HDC, path: &std::path::Path, page: u32, copies: u32) -> Result<(), String> {
    let hres = unsafe { GetDeviceCaps(Some(hdc), HORZRES) };
    let vres = unsafe { GetDeviceCaps(Some(hdc), VERTRES) };
    if hres <= 0 || vres <= 0 {
        return Err(t("打印机页面尺寸无效", "Invalid printable area").into());
    }
    let max_side = (hres.max(vres) as u32).clamp(512, 8192);

    let frame = crate::decode::decode_for_print(path, page, max_side)?;
    let (iw, ih) = (frame.width, frame.height);
    if iw == 0 || ih == 0 {
        return Err(t("图像尺寸为 0", "Image size is 0").into());
    }
    let scale = (hres as f64 / iw as f64).min(vres as f64 / ih as f64);
    let dw = ((iw as f64 * scale).round() as i32).max(1);
    let dh = ((ih as f64 * scale).round() as i32).max(1);
    let dx = (hres - dw) / 2;
    let dy = (vres - dh) / 2;

    let mut pixels = frame.pixels.as_ref().clone();
    // 预乘 BGRA 合成到白纸上；GDI 打印不处理 alpha。
    for p in pixels.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a < 255 {
            p[0] = (p[0] as u32 + 255 - a).min(255) as u8;
            p[1] = (p[1] as u32 + 255 - a).min(255) as u8;
            p[2] = (p[2] as u32 + 255 - a).min(255) as u8;
        }
        p[3] = 255;
    }

    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = iw as i32;
    bmi.bmiHeader.biHeight = -(ih as i32);
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let name: Vec<u16> = "Micasa\0".encode_utf16().collect();
    let doc = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: windows::core::PCWSTR(name.as_ptr()),
        ..Default::default()
    };

    unsafe {
        if StartDocW(hdc, &doc) <= 0 {
            return Err(t("StartDoc 失败", "StartDoc failed").into());
        }
        let mut failed = None;
        for _ in 0..copies.max(1) {
            if StartPage(hdc) <= 0 {
                failed = Some(t("StartPage 失败", "StartPage failed").to_string());
                break;
            }
            let _ = SetStretchBltMode(hdc, HALFTONE);
            let lines = StretchDIBits(
                hdc,
                dx,
                dy,
                dw,
                dh,
                0,
                0,
                iw as i32,
                ih as i32,
                Some(pixels.as_ptr() as *const core::ffi::c_void),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            if lines <= 0 || lines == windows::Win32::Graphics::Gdi::GDI_ERROR {
                failed = Some(t("StretchDIBits 失败", "StretchDIBits failed").to_string());
            }
            if EndPage(hdc) <= 0 && failed.is_none() {
                failed = Some(t("EndPage 失败", "EndPage failed").to_string());
            }
            if failed.is_some() {
                break;
            }
        }
        let end = EndDoc(hdc);
        if failed.is_none() && end <= 0 {
            failed = Some(t("EndDoc 失败", "EndDoc failed").to_string());
        }
        if let Some(e) = failed {
            return Err(e);
        }
    }
    log::line(&format!("print ok {}x{} copies={copies}", iw, ih));
    Ok(())
}
