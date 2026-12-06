use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmFlush, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_CLOAK, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW,
    GetStockObject, MonitorFromWindow, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLACK_BRUSH, DIB_RGB_COLORS, HBRUSH, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetMessageW, LoadCursorW, MessageBoxW, RegisterClassW, SendMessageW, SetForegroundWindow,
    SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow,
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MB_ICONERROR, MB_OK, MSG,
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SW_SHOW,
    SW_SHOWNOACTIVATE, ULW_OPAQUE, WINDOW_EX_STYLE, WM_COPYDATA, WM_DESTROY, WM_NCCALCSIZE,
    WNDCLASSW, WINDOW_STYLE, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
    WS_POPUP, WS_THICKFRAME, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
};

static CLASS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();

/// 窗口类名。MICASA_CLASS 可用于并行测试，避免实例互相干扰。
pub fn class_name() -> PCWSTR {
    let v = CLASS.get_or_init(|| {
        let name = std::env::var("MICASA_CLASS").unwrap_or_else(|_| "MicasaWindow".to_string());
        name.encode_utf16().chain(std::iter::once(0)).collect()
    });
    PCWSTR(v.as_ptr())
}

/// 进程实例句柄
pub fn hinstance() -> HINSTANCE {
    unsafe { HINSTANCE(GetModuleHandleW(None).map(|m| m.0).unwrap_or(std::ptr::null_mut())) }
}

pub fn register_class() -> Result<()> {
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        // 任何 GDI 擦除都用黑色，避免窗口刚出现时露白
        hbrBackground: unsafe { HBRUSH(GetStockObject(BLACK_BRUSH).0) },
        lpszClassName: class_name(),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }
    Ok(())
}

/// 创建主窗口。fullscreen=true 时使用弹出式全屏，否则是带系统边框的普通窗口。
pub fn create(fullscreen: bool, rect: RECT) -> Result<HWND> {
    // 统一用标准窗口样式：系统才会给 DWM 投影、圆角和系统背景，
    // 边缘拖拽也由 DefWindowProc 免费提供；非客户区在 WM_NCCALCSIZE 里裁掉。
    // 不要 WS_CAPTION：否则 DWM 会画最小化/最大化/关闭三颗按钮和一圈边框。
    // 阴影和 resize 命中我们自己处理（WM_NCHITTEST）。
    let _ = fullscreen;
    // WS_MAXIMIZEBOX 是为了让 Aero Snap（拖顶、Win+↑）生效，
    // 双击标题条由 WM_NCLBUTTONDBLCLK 拦掉，不会走系统最大化。
    let style = WINDOW_STYLE(WS_POPUP.0 | WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0);
    // WS_EX_NOREDIRECTIONBITMAP：DWM 不再分配重定向表面，交给 DComp
    let ex = WINDOW_EX_STYLE(0x0020_0000);
    unsafe {
        CreateWindowExW(
            ex,
            class_name(),
            w!("micasa"),
            style,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            Some(hinstance()),
            None,
        )
    }
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn message_loop() -> i32 {
    let mut msg = MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    msg.wParam.0 as i32
}

/// 已有实例就返回它的窗口。用窗口查找而不是命名互斥量：
/// windows crate 的 Result 封装会清掉 GetLastError，拿不到 ERROR_ALREADY_EXISTS。
pub fn find_existing() -> Option<HWND> {
    unsafe { FindWindowW(class_name(), None).ok() }
}

pub fn send_open(hwnd: HWND, path: &std::path::Path) {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let data = COPYDATASTRUCT {
        dwData: 1,
        cbData: (wide.len() * 2) as u32,
        lpData: wide.as_ptr() as *mut core::ffi::c_void,
    };
    unsafe {
        SendMessageW(
            hwnd,
            WM_COPYDATA,
            Some(WPARAM(0)),
            Some(LPARAM(&data as *const _ as isize)),
        );
        let _ = SetForegroundWindow(hwnd);
    }
}

/// 鼠标所在显示器的工作区
pub fn monitor_at_cursor() -> RECT {
    unsafe {
        let mut pt = POINT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
        let mon = windows::Win32::Graphics::Gdi::MonitorFromPoint(
            pt,
            windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        }
    }
}

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    gradient_color: u32,
    animation_id: i32,
}

#[repr(C)]
struct WcaData {
    attribute: i32,
    data: *mut core::ffi::c_void,
    size: usize,
}


/// 打开系统亚克力。成功返回 true；失败时上层用纯色兜底。
/// 全屏时关掉 DWM 的圆角和 1px 边框，否则屏幕四角会漏出桌面。
pub fn set_chrome(hwnd: HWND, fullscreen: bool) {
    unsafe {
        let corner = if fullscreen { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const core::ffi::c_void,
            4,
        );
        let border: u32 = if fullscreen { DWMWA_COLOR_NONE } else { 0xFFFF_FFFF };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const u32 as *const core::ffi::c_void,
            4,
        );
    }
}

pub fn enable_acrylic(hwnd: HWND) -> bool {
    unsafe {
        // 让整个客户区都算作"扩展框架"，DWM 的背景材质才能透出来
        let margins = MARGINS {
            cxLeftWidth: -1,
            cyTopHeight: -1,
            cxRightWidth: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        // Win11 22H2+
        let value: u32 = 3; // DWMSBT_TRANSIENTWINDOW
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &value as *const u32 as *const core::ffi::c_void,
            4,
        )
        .is_ok()
        {
            return true;
        }

        // Win10 1809+
        let mut policy = AccentPolicy {
            state: 4, // ACCENT_ENABLE_ACRYLICBLURBEHIND
            flags: 2,
            gradient_color: 0x0000_0000,
            animation_id: 0,
        };
        let mut data = WcaData {
            attribute: 19, // WCA_ACCENT_POLICY
            data: &mut policy as *mut _ as *mut core::ffi::c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        // 这是未文档化 API，user32.lib 里没有导出符号，只能运行时取地址
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return false;
        };
        let Some(proc) = GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute"))
        else {
            return false;
        };
        let f: unsafe extern "system" fn(HWND, *mut WcaData) -> i32 = std::mem::transmute(proc);
        f(hwnd, &mut data) != 0
    }
}

pub fn message_box(text: &str) {
    let title: Vec<u16> = "micasa\0".encode_utf16().collect();
    let body: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(body.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// 目标显示器的工作区（不含任务栏）
pub fn work_area(hwnd: HWND) -> RECT {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        }
    }
}

/// 目标显示器整块矩形（含任务栏）
pub fn monitor_rect(hwnd: HWND) -> RECT {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        }
    }
}

/// 过渡期间把窗口从 DWM 合成里藏起来，避免先看到旧内容/旧位置。
pub fn cloak(hwnd: HWND, on: bool) {
    let v = windows::core::BOOL(if on { 1 } else { 0 });
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &v as *const _ as *const core::ffi::c_void,
            4,
        );
    }
}

pub fn flush_composition() {
    unsafe {
        let _ = DwmFlush();
    }
}

/// 在切换窗口几何的瞬间盖住整个显示器，内容是切换前的屏幕快照。
/// 这样 cloak 主窗口的那几帧不会露出桌面。
pub fn show_cover(mon: RECT) -> Option<HWND> {
    let width = (mon.right - mon.left).max(1);
    let height = (mon.bottom - mon.top).max(1);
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
        let dib = match CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(d) => d,
            Err(_) => {
                let _ = DeleteDC(mem);
                ReleaseDC(None, screen);
                return None;
            }
        };
        let old = SelectObject(mem, dib.into());
        let ok = BitBlt(mem, 0, 0, width, height, Some(screen), mon.left, mon.top, SRCCOPY).is_ok();
        SelectObject(mem, old);

        if !ok {
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return None;
        }

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            w!("Static"),
            w!(""),
            WS_POPUP,
            mon.left,
            mon.top,
            width,
            height,
            None,
            None,
            None,
            None,
        )
        .ok();

        let result = if let Some(h) = hwnd {
            let dst = POINT { x: 0, y: 0 };
            let src = POINT { x: 0, y: 0 };
            let size = SIZE { cx: width, cy: height };
            let upd = UpdateLayeredWindow(
                h,
                Some(screen),
                Some(&dst),
                Some(&size),
                Some(mem),
                Some(&src),
                Default::default(),
                None,
                ULW_OPAQUE,
            );
            if upd.is_ok() {
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                Some(h)
            } else {
                let _ = DestroyWindow(h);
                None
            }
        } else {
            None
        };

        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        result
    }
}

pub fn hide_cover(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

pub fn dpi(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) as f32 / 96.0 }
}

/// 系统设置里的“在 Windows 中显示动画”。关掉时转圈应该静止。
pub fn animations_enabled() -> bool {
    let mut enabled = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled.as_bool()
}

pub fn close(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        crate::app::on_destroy();
        return LRESULT(0);
    }
    if msg == WM_NCCALCSIZE {
        // 去掉系统标题栏与非客户区，但保留 WS_THICKFRAME 的命中测试与投影
        if wparam.0 != 0 {
            return LRESULT(0);
        }
    }
    match crate::app::dispatch(hwnd, msg, wparam, lparam) {
        Some(result) => result,
        None => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
