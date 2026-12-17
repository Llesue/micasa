use std::cell::RefCell;

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, HANDLE, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmFlush, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_CLOAK, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC,
    DeleteObject, EndPaint, GetDC, GetMonitorInfoW, GetStockObject, MonitorFromRect,
    MonitorFromWindow, ReleaseDC, SelectObject, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLACK_BRUSH, DIB_RGB_COLORS, HBRUSH, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
};
use windows::Win32::UI::Accessibility::{
    HIGHCONTRASTW, HCF_HIGHCONTRASTON,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::Ime::{
    ImmAssociateContextEx, ImmDisableIME, ImmDisableTextFrameService, HIMC,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    SHGetKnownFolderPath, FOLDERID_Pictures, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    SPI_GETHIGHCONTRAST,
    GetClientRect, GetMessageW, GetWindowRect, LoadCursorW, MessageBoxW, RegisterClassW,
    SendMessageW, SetForegroundWindow, GetSystemMetrics,
    GetWindowPlacement, HICON, LoadImageW, SendMessageTimeoutW, SetWindowPos, SetWindowPlacement,
    ShowWindow, SystemParametersInfoW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR,
    LR_DEFAULTSIZE, LR_SHARED, SMTO_ABORTIFHUNG, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    TranslateMessage, WINDOWPLACEMENT, WM_SETICON, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, HTCLIENT,
    HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, MB_ICONERROR, MB_OK, MSG, SPI_GETCLIENTAREAANIMATION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE,
    WM_COPYDATA, WM_DESTROY, WM_ERASEBKGND, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT,
    WNDCLASSW, WINDOW_STYLE, WS_EX_TOOLWINDOW, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_MAXIMIZEBOX,
    WS_POPUP, WS_THICKFRAME, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
};

static CLASS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();

/// 实例身份。只有显式设置 MICASA_TEST 时才允许 MICASA_CLASS 分叉，
/// 避免普通启动被测试环境变量意外拆成多个实例。
fn instance_class() -> String {
    if std::env::var_os("MICASA_TEST").is_some() {
        std::env::var("MICASA_CLASS").unwrap_or_else(|_| "MicasaWindow".to_string())
    } else {
        "MicasaWindow".to_string()
    }
}

/// 窗口类名。MICASA_TEST=1 + MICASA_CLASS 可用于并行测试。
pub fn class_name() -> PCWSTR {
    let v = CLASS.get_or_init(|| {
        instance_class()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });
    PCWSTR(v.as_ptr())
}

/// 进程实例句柄
pub fn hinstance() -> HINSTANCE {
    unsafe { HINSTANCE(GetModuleHandleW(None).map(|m| m.0).unwrap_or(std::ptr::null_mut())) }
}

/// 无参数启动时弹系统文件选择器。返回 None 表示用户取消。
pub fn pick_image() -> Option<std::path::PathBuf> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let initialized = hr.is_ok();
    let picked = unsafe { pick_image_inner() };
    if initialized {
        unsafe { CoUninitialize() };
    }
    picked
}

unsafe fn pick_image_inner() -> Option<std::path::PathBuf> {
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;

    let mut patterns = Vec::new();
    for group in crate::settings::FORMAT_GROUPS {
        for ext in group.exts {
            patterns.push(format!("*.{ext}"));
        }
    }
    let pattern = patterns.join(";");
    let title = crate::i18n::t("打开图片", "Open image");
    let images = crate::i18n::t("图片", "Images");
    let all = crate::i18n::t("所有文件", "All files");

    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let images_w: Vec<u16> = images.encode_utf16().chain(std::iter::once(0)).collect();
    let pattern_w: Vec<u16> = pattern.encode_utf16().chain(std::iter::once(0)).collect();
    let all_w: Vec<u16> = all.encode_utf16().chain(std::iter::once(0)).collect();
    let all_pattern_w: Vec<u16> = "*.*".encode_utf16().chain(std::iter::once(0)).collect();
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: PCWSTR(images_w.as_ptr()),
            pszSpec: PCWSTR(pattern_w.as_ptr()),
        },
        COMDLG_FILTERSPEC {
            pszName: PCWSTR(all_w.as_ptr()),
            pszSpec: PCWSTR(all_pattern_w.as_ptr()),
        },
    ];

    unsafe {
        dialog.SetFileTypes(&filters).ok()?;
        dialog.SetFileTypeIndex(1).ok()?;
        dialog
            .SetOptions(
                FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
            )
            .ok()?;
        if let Ok(pictures) = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) {
            let item: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(PCWSTR(pictures.0), None);
            if let Ok(item) = item {
                let _ = dialog.SetFolder(&item);
            }
            CoTaskMemFree(Some(pictures.0 as *const _));
        }
        dialog.SetTitle(PCWSTR(title_w.as_ptr())).ok()?;
        if dialog.Show(None).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(std::path::PathBuf::from)
    }
}

/// 看图器窗口没有文本输入，关闭本线程的 IME/TSF 文本服务，
/// 避免中文输入法截获 `i` 等快捷键；不影响其他进程/窗口的输入法状态。
pub fn disable_ime_for_thread() {
    unsafe {
        let _ = ImmDisableIME(0);
        let _ = ImmDisableTextFrameService(0);
    }
}

fn detach_ime(hwnd: HWND) {
    unsafe {
        let _ = ImmAssociateContextEx(hwnd, HIMC(std::ptr::null_mut()), 0);
    }
}

pub fn register_class() -> Result<()> {
    let mut wc = WNDCLASSW {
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
        if let Ok(h) = LoadImageW(
            Some(hinstance()),
            PCWSTR(std::ptr::dangling::<u16>()),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        ) {
            wc.hIcon = HICON(h.0);
        }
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
    let hwnd = unsafe {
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
    }?;
    detach_ime(hwnd);
    unsafe {
        if let Ok(h) = LoadImageW(
            Some(hinstance()),
            PCWSTR(std::ptr::dangling::<u16>()),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(h.0 as isize)),
            );
        }
        if let Ok(h) = LoadImageW(
            Some(hinstance()),
            PCWSTR(std::ptr::dangling::<u16>()),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(h.0 as isize)),
            );
        }
    }
    Ok(hwnd)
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

/// 进程级单实例锁。用 %TEMP% 下的独占打开文件，而不是窗口查找：
/// 多个进程同时启动时窗口可能还没建出来，窗口查找会漏。
pub struct InstanceLock {
    handle: HANDLE,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

pub enum LockState {
    #[allow(dead_code)] // 句柄只用来占锁，Drop 时释放
    Primary(InstanceLock),
    Secondary,
    Unavailable,
}

pub fn acquire_instance_lock() -> LockState {
    let safe: String = instance_class()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    // 命名 mutex 由内核持有，不受 %TEMP% 清理/权限影响。
    let name = format!("Local\\MicasaViewer-{safe}");
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        match CreateMutexW(None, true, PCWSTR(wide.as_ptr())) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    LockState::Secondary
                } else {
                    LockState::Primary(InstanceLock { handle })
                }
            }
            Err(e) => {
                crate::log::line(&format!("instance mutex failed: {e}"));
                LockState::Unavailable
            }
        }
    }
}

/// 已有实例就返回它的窗口。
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
    // 不用 SendMessage：主实例忙大图时，同步消息会把次要实例一起挂住。
    unsafe {
        let _ = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const _ as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        );
        let _ = SetForegroundWindow(hwnd);
    }
}

/// 无参数启动命中已有实例时，只把已有窗口提到前面，不再弹第二个文件框。
pub fn focus(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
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

/// 亚克力需要 Win11 22H2+（build 22621+）的 DWM system backdrop。
/// Win10 及更早版本禁用亚克力，由上层的毛玻璃模式接管。
/// 可用的亚克力后端。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AcrylicBackend {
    None,
    /// Win10 1809+ / Win11 21H2 的经典 WCA 亚克力（未文档化，模糊半径固定）。
    Accent,
    /// Win11 22H2+ 的 WUC 自绘实时亚克力（模糊可调）。
    Wuc,
}

fn windows_version() -> (u32, u32) {
    unsafe {
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn RtlGetVersion(
                info: *mut windows::Win32::System::SystemInformation::OSVERSIONINFOW,
            ) -> i32;
        }
        let mut info =
            windows::Win32::System::SystemInformation::OSVERSIONINFOW {
                dwOSVersionInfoSize: std::mem::size_of::<
                    windows::Win32::System::SystemInformation::OSVERSIONINFOW,
                >() as u32,
                ..Default::default()
            };
        let status = RtlGetVersion(&mut info);
        if status == 0 {
            (info.dwMajorVersion, info.dwBuildNumber)
        } else {
            (0, 0)
        }
    }
}

fn wca_available() -> bool {
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else {
            return false;
        };
        GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")).is_some()
    }
}

pub fn acrylic_backend() -> AcrylicBackend {
    static BACKEND: std::sync::OnceLock<AcrylicBackend> = std::sync::OnceLock::new();
    *BACKEND.get_or_init(|| {
        let (major, build) = windows_version();
        if major < 10 {
            return AcrylicBackend::None;
        }
        if build >= 22621 {
            return AcrylicBackend::Wuc;
        }
        if build >= 17763 && wca_available() {
            return AcrylicBackend::Accent;
        }
        AcrylicBackend::None
    })
}

/// 系统亚克力是否可用（Win11 22H2+ 的 WUC 或 Win10 1809+ 的 WCA）。
pub fn acrylic_supported() -> bool {
    acrylic_backend() != AcrylicBackend::None
}

/// 是否支持 Win11 22H2+ 的 WUC 自绘实时亚克力（可调模糊）。
pub fn wuc_supported() -> bool {
    acrylic_backend() == AcrylicBackend::Wuc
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

unsafe fn set_accent(hwnd: HWND, state: i32) -> bool {
    unsafe {
        let mut policy = AccentPolicy {
            state,
            flags: 2,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = WcaData {
            attribute: 19, // WCA_ACCENT_POLICY
            data: &mut policy as *mut _ as *mut core::ffi::c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        // 未文档化 API，user32.lib 没有导出符号，只能运行时取地址。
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

/// 切换主窗口是否置顶。
pub fn set_topmost(hwnd: HWND, on: bool) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// 窗口外框物理像素矩形。
pub fn window_rect(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut rc);
    }
    rc
}

/// 亚克力外观：跟随系统深浅色取染色/亮度层参数，以及高对比度/省电/关闭透明效果时的纯色兜底。
#[derive(Clone, Copy, PartialEq)]
pub struct AcrylicLook {
    pub light: bool,
    pub use_fallback: bool,
}

fn reg_dword(subkey: &str, value: &str) -> Option<u32> {
    let sub: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if err.0 == 0 {
        Some(data)
    } else {
        None
    }
}

pub fn acrylic_look() -> AcrylicLook {
    const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    let light = reg_dword(PERSONALIZE, "AppsUseLightTheme").map(|v| v != 0).unwrap_or(false);
    let transparency_off = reg_dword(PERSONALIZE, "EnableTransparency") == Some(0);
    let high_contrast = unsafe {
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            std::mem::size_of::<HIGHCONTRASTW>() as u32,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
    };
    let battery_saver = unsafe {
        let mut status = SYSTEM_POWER_STATUS::default();
        GetSystemPowerStatus(&mut status).is_ok() && status.SystemStatusFlag != 0
    };
    let use_fallback = transparency_off || high_contrast || battery_saver;
    AcrylicLook {
        light,
        use_fallback,
    }
}

/// 应用窗口背景材质。返回 true 表示系统亚克力材质正在生效。
/// Win11 22H2+ 走 DWM system backdrop（WUC 激活时由 WUC 自绘，不启用 DWM 材质）；
/// Win10 1809+ 走 WCA 经典亚克力；毛玻璃/纯色会关闭系统材质并返回 false。
pub fn set_backdrop(
    hwnd: HWND,
    mode: crate::settings::BackgroundMode,
    wuc_backdrop: bool,
) -> bool {
    use crate::settings::BackgroundMode;
    let backend = acrylic_backend();
    let want_acrylic = matches!(mode, BackgroundMode::Acrylic) && !wuc_backdrop;
    let extend = MARGINS {
        cxLeftWidth: -1,
        cyTopHeight: -1,
        cxRightWidth: -1,
        cyBottomHeight: -1,
    };
    unsafe {
        if want_acrylic && backend == AcrylicBackend::Wuc {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &extend);
            let kind: u32 = 3; // DWMSBT_TRANSIENTWINDOW
            let ok = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &kind as *const u32 as *const core::ffi::c_void,
                4,
            )
            .is_ok();
            if ok {
                let _ = set_accent(hwnd, 0);
                return true;
            }
            // Win11 22H2+ 上 DWM system backdrop 失败时，退回经典 WCA。
            let _ = set_accent(hwnd, 0);
            return set_accent(hwnd, 4);
        }
        if want_acrylic && backend == AcrylicBackend::Accent {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &extend);
            return set_accent(hwnd, 4);
        }
        // 亚克力需要把整个客户区扩成 DWM 框架，材质才透得出来；
        // 毛玻璃/纯色把边距清零，避免扩展框架垫一层系统纯白，
        // 这样纯色的半透明区域才能由 DComp 直接和桌面合成。
        let _ = set_accent(hwnd, 0);
        let margins = MARGINS::default();
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let kind: u32 = 0; // DWMSBT_AUTO
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &kind as *const u32 as *const core::ffi::c_void,
            4,
        );
        false
    }
}

/// 客户区在屏幕上的物理像素矩形（多屏/DPI 下也准确）。
pub fn client_rect_screen(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
    }
    RECT {
        left: pt.x,
        top: pt.y,
        right: pt.x + (rc.right - rc.left).max(1),
        bottom: pt.y + (rc.bottom - rc.top).max(1),
    }
}


static SETTINGS_CLASS: std::sync::OnceLock<()> = std::sync::OnceLock::new();

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE && wparam.0 != 0 {
        // 去掉 WS_THICKFRAME 的非客户区，但保留 DWM 投影和圆角
        return LRESULT(0);
    }
    match crate::app::dispatch_settings(hwnd, msg, wparam, lparam) {
        Some(result) => result,
        None => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ensure_settings_class() {
    SETTINGS_CLASS.get_or_init(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wndproc),
            hInstance: hinstance(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: w!("MicasaSettings"),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

/// 独立的设置窗口：普通弹出窗口，拥有者设为主窗口，可拖到看图器窗口之外。
pub fn create_settings_window(owner: HWND, rect: RECT) -> Result<HWND> {
    ensure_settings_class();
    let style = WINDOW_STYLE(WS_POPUP.0 | WS_THICKFRAME.0);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("MicasaSettings"),
            w!("micasa settings"),
            style,
            rect.left,
            rect.top,
            (rect.right - rect.left).max(1),
            (rect.bottom - rect.top).max(1),
            Some(owner),
            None,
            Some(hinstance()),
            None,
        )
    }?;
    detach_ime(hwnd);
    set_chrome(hwnd, false);
    Ok(hwnd)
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

/// 校验记忆窗口：尺寸合理，并且至少和某块显示器相交。
pub fn validate_window_memory(mem: crate::settings::WindowMemory) -> Option<crate::settings::WindowMemory> {
    let w = mem.right - mem.left;
    let h = mem.bottom - mem.top;
    if w < 200 || h < 150 || w > 20000 || h > 20000 {
        return None;
    }
    let rect = RECT {
        left: mem.left,
        top: mem.top,
        right: mem.right,
        bottom: mem.bottom,
    };
    let mon = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
    if mon.0.is_null() {
        return None;
    }
    Some(crate::settings::WindowMemory {
        show: if mem.show == 3 { 3 } else { 1 },
        ..mem
    })
}

/// 把记忆窗口转成 WINDOWPLACEMENT。记忆只保存普通窗口矩形，
/// 最大化状态由 showCmd 恢复。
pub fn placement_from_memory(
    mem: crate::settings::WindowMemory,
) -> Option<WINDOWPLACEMENT> {
    let mem = validate_window_memory(mem)?;
    Some(WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        showCmd: mem.show as u32,
        rcNormalPosition: RECT {
            left: mem.left,
            top: mem.top,
            right: mem.right,
            bottom: mem.bottom,
        },
        ..Default::default()
    })
}

/// 应用记忆窗口；窗口已经存在时用于退出全屏/启动恢复。
pub fn apply_window_memory(hwnd: HWND, mem: crate::settings::WindowMemory) -> bool {
    let Some(placement) = placement_from_memory(mem) else {
        return false;
    };
    unsafe { SetWindowPlacement(hwnd, &placement).is_ok() }
}

/// 读取当前窗口的“普通窗口矩形 + 最大化状态”。
pub fn current_window_memory(hwnd: HWND) -> Option<crate::settings::WindowMemory> {
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut placement).ok()? };
    let rect = placement.rcNormalPosition;
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w < 200 || h < 150 {
        return None;
    }
    Some(crate::settings::WindowMemory {
        show: if placement.showCmd == 3 { 3 } else { 1 },
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    })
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

/// 切换几何期间盖住整个显示器的快照窗口。
/// 用普通窗口 + WM_PAINT 画 BitBlt 的位图，不走 layered window：
/// UpdateLayeredWindow 在部分机器上直接返回 ERROR_GEN_FAILURE。
struct CoverGdi {
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    width: i32,
    height: i32,
}

thread_local! {
    static COVER_GDI: RefCell<Option<CoverGdi>> = const { RefCell::new(None) };
}
static COVER_CLASS: std::sync::OnceLock<()> = std::sync::OnceLock::new();

fn free_cover(c: CoverGdi) {
    unsafe {
        let _ = SelectObject(c.mem, c.old);
        let _ = DeleteObject(c.bmp.into());
        let _ = DeleteDC(c.mem);
    }
}

unsafe extern "system" fn cover_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            COVER_GDI.with(|g| {
                if let Some(c) = g.borrow().as_ref() {
                    let _ = BitBlt(hdc, 0, 0, c.width, c.height, Some(c.mem), 0, 0, SRCCOPY);
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        WM_NCDESTROY => {
            let c = COVER_GDI.with(|g| g.borrow_mut().take());
            if let Some(c) = c {
                free_cover(c);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ensure_cover_class() {
    COVER_CLASS.get_or_init(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(cover_wndproc),
            hInstance: hinstance(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszClassName: w!("MicasaCover"),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

/// 抓一张当前屏幕，盖在最前面。窗口内容是静态快照，等主窗口换完几何
/// 并且新帧上屏后再销毁，中间不会露出桌面。
pub fn show_cover(mon: RECT) -> Option<HWND> {
    let width = (mon.right - mon.left).max(1);
    let height = (mon.bottom - mon.top).max(1);
    ensure_cover_class();
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(Some(screen));
        if mem.is_invalid() {
            ReleaseDC(None, screen);
            return None;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height; // 自上而下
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
        ReleaseDC(None, screen);

        if !ok {
            let _ = SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem);
            return None;
        }

        COVER_GDI.with(|g| {
            let prev = g.borrow_mut().replace(CoverGdi { mem, bmp: dib, old, width, height });
            if let Some(c) = prev {
                free_cover(c);
            }
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("MicasaCover"),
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
        );
        match hwnd {
            Ok(h) => {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                // 同步画一遍，保证快照在下一帧合成前就已经在位图上
                let _ = UpdateWindow(h);
                Some(h)
            }
            Err(_) => {
                let c = COVER_GDI.with(|g| g.borrow_mut().take());
                if let Some(c) = c {
                    free_cover(c);
                }
                None
            }
        }
    }
}

/// 主窗口切到 topmost 后会盖过快照，这里把快照重新提到最前。
pub fn raise_cover(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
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

/// 进入毛玻璃时动态补抓桌面：短暂用 WDA_EXCLUDEFROMCAPTURE 排除自身，抓完恢复。
pub fn capture_desktop_excluding(hwnd: HWND) -> Option<crate::backdrop::Desk> {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
    unsafe {
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let desk = crate::backdrop::Desk::capture_screen();
        let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
        desk
    }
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
