//! 应用状态机：窗口、输入、绘制。

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData, COPYDATASTRUCT,
};
use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, GlobalAlloc, GlobalLock, GlobalUnlock,
    LowMemoryResourceNotification, QueryMemoryResourceNotification, GMEM_MOVEABLE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, ReleaseCapture, SetCapture, VK_ADD, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_F1, VK_F11, VK_LEFT, VK_OEM_MINUS, VK_OEM_PLUS, VK_RIGHT, VK_SUBTRACT,
    VK_UP,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, ShellExecuteW, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, GetWindowPlacement, IsIconic, KillTimer, PostQuitMessage,
    SendMessageW, SetCursor, SetTimer, SetWindowPlacement, SetWindowPos, HTBOTTOM,
    HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
    HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SW_SHOWNORMAL, WINDOWPLACEMENT,
    WM_ACTIVATE, WM_CLOSE, WM_COPYDATA, WM_DPICHANGED, WM_DROPFILES, WM_ENTERSIZEMOVE,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT,
    WM_SETTINGCHANGE, WM_SIZE, WM_TIMER,
};

use crate::decode::{CropRect, Decoder, Event, Frame, WM_FRAME_READY};
use crate::details::{Details, DetailsCacheKey};
use crate::files;
use crate::log;
use crate::render::{rect, Align, Bitmap, Color, Renderer};
use crate::scan::{ScanResult, Scanner, WM_SCAN_READY};
use crate::settings::{AlphaBg, BackgroundMode, OpenZoom, Settings, WheelMode};
use crate::settings_ui::{Action as SettingsAction, SettingsUi};
use crate::thumbs::{ThumbWorker, WM_THUMB_READY};
use crate::view::View;

mod loupe;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

// WM_TIMER 默认精度是 15.6ms，不抬高的话 144Hz 屏也只能跑到 60fps
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

const RESPONSIVE_SLOPE: f32 = 0.6;
const GLASS_FADE_SECS: f32 = 0.20;

/// 起步有一点速度、结尾速度为 0，避免 ease-in-out 的迟滞和 ease-out 的起步跳。
fn ease_responsive(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let a = RESPONSIVE_SLOPE;
    a * t + (3.0 - 2.0 * a) * t * t + (a - 2.0) * t * t * t
}

fn ease_responsive_slope0() -> f64 {
    RESPONSIVE_SLOPE as f64
}

const TIMER_TICK: usize = 1;
const TITLE_H: f32 = 36.0;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const NARROW_DETAILS_WIDTH: f32 = 560.0;
const NARROW_FILM_WIDTH: f32 = 440.0;
const CAPSULE_PAD: f32 = 10.0;
const CAPSULE_H: f32 = 26.0;
const DETAILS_MEM_CACHE_MAX: usize = 64;

// 右上角加载状态：150ms 内完成就当没发生；转圈至少停留 300ms 再切对勾；
// 对勾停 500ms、淡出 180ms。
const LOAD_DELAY: Duration = Duration::from_millis(150);
const LOAD_SPIN_MIN: Duration = Duration::from_millis(300);
const LOAD_CHECK_HOLD: f32 = 0.50;
const LOAD_CHECK_FADE: f32 = 0.18;

// 长按方向键：2 秒内从慢到快，同时把切换动画缩短到 0。
const NAV_HOLD_RAMP: f32 = 2.0;
const NAV_INTERVAL_START: f32 = 0.22;
const NAV_INTERVAL_END: f32 = 0.045;
// 长按期间最多等这么久让当前图的主帧上屏；超时则继续，避免坏图卡死。
const NAV_WAIT_TIMEOUT: Duration = Duration::from_millis(300);
const NAV_WAIT_HARD_TIMEOUT: Duration = Duration::from_secs(15);
const NAV_TRANSITION_BASE: f32 = 0.18;
const NAV_TRANSITION_PREVIEW: f32 = 0.22;
const NAV_TRANSITION_MIN: f32 = 0.05;

// 圆形放大镜
const LOUPE_DIAMETER: f32 = 220.0;

#[derive(Clone, Copy)]
struct NavHold {
    dir: isize,
    start: Instant,
    next: Instant,
    awaiting_frame: bool,
    wait_since: Instant,
    steps: u8,
}

fn nav_hold_interval(elapsed: f32) -> Duration {
    let t = (elapsed / NAV_HOLD_RAMP).clamp(0.0, 1.0);
    let e = t * t * (3.0 - 2.0 * t);
    let secs = NAV_INTERVAL_START + (NAV_INTERVAL_END - NAV_INTERVAL_START) * e;
    Duration::from_secs_f32(secs)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fullscreen,
    Window,
}

enum ThumbState {
    Loading,
    Ready { bmp: Bitmap, w: u32, h: u32 },
    Failed,
}

struct Filmstrip {
    reveal: f32,
    near: bool,
    scroll: f32,
    target: f32,
    center_pending: bool,
    bar: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    slots: Vec<(
        usize,
        windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    )>,
}

impl Filmstrip {
    fn new() -> Self {
        let zero = rect(0.0, 0.0, 0.0, 0.0);
        Self {
            reveal: 0.0,
            near: false,
            scroll: 0.0,
            target: 0.0,
            center_pending: true,
            bar: zero,
            slots: Vec::new(),
        }
    }
}

struct GifPlayback {
    frames: Vec<Option<Bitmap>>,
    delays: Vec<u32>,
    loops: u16,
    loops_done: u16,
    index: usize,
    next: Instant,
    playing: bool,
    total: usize,
    ring: bool,
    cycle: u32,
    width: u32,
    height: u32,
    restart_pending: bool,
}

struct Loaded {
    bitmap: Bitmap,
    width: u32,
    height: u32,
    full_side: u32,
    is_preview: bool,
    has_alpha: bool,
    hist: Vec<u32>,
    /// 保留一份 CPU 像素（大图按预算丢弃），旋转时可直接转，否则异步重解。
    pixels: std::sync::Arc<Vec<u8>>,
}

struct CropLoaded {
    bitmap: Bitmap,
    #[allow(dead_code)]
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// 裁剪位图长边 / 裁剪图长边，<=1；用于判断是否需要重新裁剪
    zoom: f64,
}

#[derive(Clone, Copy)]
struct RotAnim {
    start: Instant,
    clockwise: bool,
}

struct LoupeView {
    bitmap: Bitmap,
    width: u32,
    height: u32,
    cursor: (f32, f32),
}

/// 右上角加载指示的状态机。refine 不参与，避免每次缩放都转圈。
#[derive(Clone, Copy, PartialEq)]
enum LoadMark {
    Idle,
    /// 已发起加载，但还没到 150ms，先不显示
    Pending {
        since: Instant,
    },
    /// 转圈中；settle 是“最早可以切对勾”的时刻
    Spinning {
        since: Instant,
        settle: Option<Instant>,
    },
    /// 对勾，spin 用于和转圈做交叉淡出
    Done {
        since: Instant,
        spin: Instant,
    },
    /// 旋转后需要重新解码；显示“旋转中…”
    Rotating {
        since: Instant,
    },
    /// 解码失败，常驻
    Failed,
}

/// 缺系统 codec 时的安装提示。按钮是（文案，Store 产品 ID）。
struct CodecPrompt {
    title: (&'static str, &'static str),
    hint: (&'static str, &'static str),
    note: (&'static str, &'static str),
    buttons: &'static [((&'static str, &'static str), &'static str)],
}

const WEBP_PROMPT: CodecPrompt = CodecPrompt {
    title: (
        "需要安装 WebP Image Extension",
        "WebP Image Extension required",
    ),
    hint: (
        "安装后请重启 micasa，再打开图片",
        "Restart micasa after installing, then reopen the image",
    ),
    note: ("产品 ID 9PG2DK419DRG", "Product ID 9PG2DK419DRG"),
    buttons: &[(
        ("打开 Microsoft Store", "Open Microsoft Store"),
        "9PG2DK419DRG",
    )],
};

const HEIC_PROMPT: CodecPrompt = CodecPrompt {
    title: ("需要 HEIF 图像扩展", "HEIF Image Extension required"),
    hint: (
        "HEVC 解码器可能也要装，装完重启 micasa",
        "The HEVC decoder may also be needed; restart micasa after installing",
    ),
    note: (
        "HEIF 9PMMSR1CGPWG · HEVC 9NMZLZ57R3T7",
        "HEIF 9PMMSR1CGPWG · HEVC 9NMZLZ57R3T7",
    ),
    buttons: &[
        (("安装 HEIF 扩展", "Install HEIF extension"), "9PMMSR1CGPWG"),
        (("安装 HEVC 扩展", "Install HEVC extension"), "9NMZLZ57R3T7"),
    ],
};

const HEVC_PROMPT: CodecPrompt = CodecPrompt {
    title: ("需要 HEVC 视频扩展", "HEVC Video Extension required"),
    hint: (
        "HEIF 扩展已装好，还缺 HEVC 解码器",
        "HEIF is installed; the HEVC decoder is still missing",
    ),
    note: ("产品 ID 9NMZLZ57R3T7", "Product ID 9NMZLZ57R3T7"),
    buttons: &[(("安装 HEVC 扩展", "Install HEVC extension"), "9NMZLZ57R3T7")],
};

const AVIF_PROMPT: CodecPrompt = CodecPrompt {
    title: ("需要 AV1 Video Extension", "AV1 Video Extension required"),
    hint: (
        "安装后请重启 micasa，再打开图片",
        "Restart micasa after installing, then reopen the image",
    ),
    note: ("产品 ID 9MVZQVXJBQ9V", "Product ID 9MVZQVXJBQ9V"),
    buttons: &[(
        ("打开 Microsoft Store", "Open Microsoft Store"),
        "9MVZQVXJBQ9V",
    )],
};

fn codec_prompt_for(path: &std::path::Path, message: &str) -> Option<&'static CodecPrompt> {
    // WIC 缺组件；0xC00D5212 是装了解析器但缺底层 codec（如 HEIF 已装、HEVC 未装）
    let m = message.to_ascii_uppercase();
    if !["0X88982F50", "0X88982F8B", "0XC00D5212"]
        .iter()
        .any(|code| m.contains(code))
    {
        return None;
    }
    // 0xC00D5212：容器解析器在，但底层视频 codec 缺失。
    // HEIC 走到这里说明 HEIF 扩展已经装了，只差 HEVC。
    let codec_missing = m.contains("0XC00D5212");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "webp" => Some(&WEBP_PROMPT),
        "heic" | "heif" if codec_missing => Some(&HEVC_PROMPT),
        "heic" | "heif" => Some(&HEIC_PROMPT),
        "avif" => Some(&AVIF_PROMPT),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ZoomEase {
    Out,
    Smooth,
    Responsive,
}

#[derive(Clone, Copy)]
struct ScreenPath {
    p0: (f64, f64),
    p1: (f64, f64),
    m0: (f64, f64),
    iw: f64,
    ih: f64,
    vw: f64,
    vh: f64,
}

#[derive(Clone, Copy)]
struct ZoomAnim {
    z0: f64,
    z1: f64,
    cx0: f64,
    cy0: f64,
    cx1: f64,
    cy1: f64,
    // 第一帧才启动：避免点击到首个 tick 之间延迟导致首帧直接跳 10%+
    start: Option<Instant>,
    // 鼠标下的图像点 + 屏幕偏移：放大时用它逐帧钉住锚点
    anchor: Option<(f64, f64, f64, f64)>,
    // 回中用 ease-in-out，首尾速度都接近 0；锚点放大保持 ease-out。
    ease: ZoomEase,
    dur: f32,
    // 屏幕空间 Hermite 路径：起点锚定双击点，终点回到 fit 中央。
    screen: Option<ScreenPath>,
}

struct Drag {
    start: (f32, f32),
    cx: f64,
    cy: f64,
    moved: bool,
    last_x: f32,
    last_y: f32,
    last_t: Instant,
    vx: f64,
    vy: f64,
}

struct App {
    hwnd: HWND,
    mode: Mode,
    dpi: f32,

    path: PathBuf,
    folder: Vec<PathBuf>,
    index: usize,

    view: View,
    frame: Option<Loaded>,
    crop: Option<CropLoaded>,
    tile_ring: crate::tile_ring::TileRing,
    crop_pending: bool,
    crop_failed: bool,
    crop_key: Option<(u32, u32, u32, u32, u32)>,
    image_dims: (f64, f64),
    // UI 显示快照：切图时保持上一张的详情/文件名/按钮，等新帧和详情就绪再整体替换。
    ui_path: PathBuf,
    ui_index: usize,
    ui_dims: (f64, f64),
    ui_rotate: crate::rotate::Support,
    ui_has_frame: bool,
    prev_hold: bool,
    appear_dur: f32,
    nav_present_pending: bool,

    renderer: Renderer,
    desk: Option<crate::backdrop::Desk>,
    glass_bg: Option<Bitmap>,
    glass_prev: Option<Bitmap>,
    glass_xfade: f32,
    glass_worker: Option<crate::backdrop::GlassWorker>,
    glass_gen: u64,
    glass_reveal_after_refresh: bool,
    img_blur: Option<Bitmap>,
    img_blur_dims: (u32, u32),
    glass_fade: f32,
    glass_fade_from: f32,
    glass_fade_to: f32,
    glass_fade_start: Option<Instant>,
    glass_dragging: bool,
    glass_drop_pending: bool,
    glass_refresh_at: Option<Instant>,
    glass_refresh_after_cover: bool,
    in_toggle: bool,
    active: bool,
    decoder: Decoder,
    loupe_decoder: Option<Decoder>,
    pano_decoder: Option<Decoder>,
    scanner: Option<Scanner>,
    gen: u64,
    scan_gen: u64,
    scan_pending: bool,
    scan_deferred: bool,
    page: u32,
    pages: u32,
    requested_side: u32,
    rotate_support: crate::rotate::Support,
    rot_anim: Option<RotAnim>,
    inverted: bool,
    nav_hold: Option<NavHold>,
    nav_anim_scale: f32,
    loupe_active: bool,
    loupe_pinned: bool,
    loupe_shift_held: bool,
    loupe_cursor: Option<(f32, f32)>,
    loupe_view: Option<LoupeView>,
    loupe_gen: u64,
    loupe_next: Instant,
    loupe_req: Option<(f32, f32)>,
    pano_active: bool,
    pano_available: bool,
    pano_auto_attempted: bool,
    pano_ready: bool,
    pano_gen: u64,
    pano_yaw: f32,
    pano_pitch: f32,
    pano_fov: f32,
    pano_fov_target: f32,
    pano_auto: bool,
    pano_auto_dir: f32,
    print_status: Option<(String, Instant)>,

    overlay_alpha: f32,
    last_input: Instant,
    drag: Option<Drag>,
    error: Option<String>,
    pressed_button: Option<u8>,
    system_bg: bool,
    acrylic_look: crate::window::AcrylicLook,
    next_theme_check: Instant,
    applied_background: BackgroundMode,
    applied_glass_blur: f32,
    applied_image_blur: f32,
    applied_formats: u32,
    applied_acrylic_blur: f32,
    applied_nav_bar: bool,
    settings_changed_live: bool,
    pan_vel_x: f64,
    pan_vel_y: f64,
    last_img_blur: Instant,
    prefetch: Option<crate::prefetch::PrefetchWorker>,
    prefetch_armed: Option<(PathBuf, u64, usize)>,
    details_prefetch_armed: Option<(PathBuf, u64, usize)>,
    memory_low: bool,
    mem_notify: Option<HANDLE>,
    last_mem_check: Instant,
    wuc_blur_pending: Option<f32>,
    wuc_blur_at: Option<Instant>,
    settings_live_since: Instant,
    inactive_reclaimed: bool,
    timer_ms: std::cell::Cell<u32>,
    timer_period: std::cell::Cell<bool>,
    tick_fast_ms: std::cell::Cell<u32>,
    bench_switch_at: Option<Instant>,
    bench_preview_logged: bool,
    bench_base_logged: bool,
    bench_mem_at: Instant,
    bench_peak_ws: u64,
    bench_peak_tile: usize,
    pointer_moves: u64,
    pointer_frames: u64,
    topmost_override: Option<bool>,
    last_always_on_top: bool,
    prev: Option<Loaded>,
    transition: f32,
    transition_dur: f32,
    prev_refine: bool,
    prev_dir: f32,
    pending_dir: f32,
    zoom_anim: Option<ZoomAnim>,
    appear: f32,
    closing: Option<Instant>,
    zoom_target: f64,
    zoom_anchor: (f64, f64),
    last_tick: Instant,
    hover_button: Option<u8>,
    pending_click: Option<(f32, f32, Instant)>,
    pinned_hidden: bool,
    pin_anchor: (f32, f32),
    zoom_test: bool,
    toggle_at: Option<Instant>,
    flow: Option<(Instant, u8)>,
    last_capsule: (f32, f32, f32, f32),
    menu_open: bool,
    menu_hover: Option<u8>,
    menu_rects: Vec<(windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, u8)>,
    menu_panel: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    about_open: bool,
    about_panel: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    about_link: Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F>,
    about_close: Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F>,
    help_open: bool,
    help_panel: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    help_close: Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F>,
    load_mark: LoadMark,
    animations: bool,
    image_anim: bool,
    settings: Settings,
    settings_ui: SettingsUi,
    settings_hwnd: Option<HWND>,
    settings_renderer: Option<Renderer>,
    show_glass: bool,
    codec_support: crate::decode::ExtensionSupport,
    modal_click_swallow: bool,
    thumb_worker: Option<ThumbWorker>,
    thumbs: HashMap<PathBuf, ThumbState>,
    strip_gen: u64,
    film: Filmstrip,
    details_open: bool,
    last_details_default: bool,
    details_scroll: f32,
    details_max_scroll: f32,
    details_gps_hit: Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F>,
    details: Option<Details>,
    details_key: Option<(PathBuf, u64)>,
    details_worker: crate::details::DetailsWorker,
    details_req_key: Option<DetailsCacheKey>,
    details_full: bool,
    details_view_key: Option<DetailsCacheKey>,
    details_mem: HashMap<DetailsCacheKey, Details>,
    details_mem_order: VecDeque<DetailsCacheKey>,
    details_show_gps: bool,
    hist_bmp: Option<Bitmap>,
    details_cache: Option<Bitmap>,
    details_cache_key: u64,
    prefetched_frame_gen: Option<u64>,
    tile_load_active: bool,
    gif: Option<GifPlayback>,
    codec_prompt: Option<&'static CodecPrompt>,
    codec_buttons: Vec<(
        windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
        &'static str,
    )>,
    zoom_hint: Option<(f64, Instant)>,
    details_copy_hit: Option<windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F>,
    details_copied: Option<Instant>,
    last_title_click: Option<(Instant, f32, f32)>,
    dbl_test: Option<(Instant, u8)>,
    anim_logged: u8,
    title_drag: Option<(f32, f32)>,
    pending_native_move: Option<POINT>,
    shot_path: Option<String>,
    shot_done: bool,
    start_in_window: bool,
    toggled_once: bool,
    cover_pending: Option<(HWND, Instant)>,
    windowed_placement: Option<WINDOWPLACEMENT>,
}

/// 首帧前只做一次本地缓存查询；不枚举目录、不逐文件 stat。
/// 返回 (列表, 当前下标, 是否需要后台扫描)。
fn initial_folder(path: &std::path::Path, settings: &Settings) -> (Vec<PathBuf>, usize, bool) {
    let t0 = Instant::now();
    if let Some(cached) = crate::cache::load(path, settings.formats_mask()) {
        let dir = files::folder_of(path);
        let (folder, index) = files::from_names(dir, &cached.names, path);
        log::line(&format!(
            "folder cache hit n={} stale={} in {:?}",
            folder.len(),
            cached.stale,
            t0.elapsed()
        ));
        return (folder, index, cached.stale);
    }
    log::line(&format!("folder cache miss in {:?}", t0.elapsed()));
    (vec![path.to_path_buf()], 0, true)
}

pub fn run(path: PathBuf) -> Result<()> {
    let t_run = Instant::now();
    // UI 线程用 STA：WIC/D2D/DWrite 以及后面的拖放都需要 COM
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    crate::window::disable_ime_for_thread();
    crate::window::register_class()?;

    let settings = Settings::load();
    let mon = crate::window::monitor_at_cursor();
    let env_window = std::env::var_os("MICASA_WINMODE").is_some();
    let setting_window = !settings.start_fullscreen && !env_window;
    let start_window = env_window || setting_window;
    let start_memory = if start_window && settings.remember_window {
        settings
            .window_memory
            .and_then(crate::window::validate_window_memory)
    } else {
        None
    };
    let start_maximized = start_memory.map(|m| m.show == 3).unwrap_or(false);
    let start = if start_window {
        if let Some(m) = start_memory {
            RECT {
                left: m.left,
                top: m.top,
                right: m.right,
                bottom: m.bottom,
            }
        } else {
            let mon_w = (mon.right - mon.left).max(64);
            let mon_h = (mon.bottom - mon.top).max(64);
            let ww = (mon_w * 3 / 4).clamp(800, 1400);
            let wh = (mon_h * 3 / 4).clamp(600, 900);
            RECT {
                left: mon.left + (mon_w - ww) / 2,
                top: mon.top + (mon_h - wh) / 2,
                right: mon.left + (mon_w - ww) / 2 + ww,
                bottom: mon.top + (mon_h - wh) / 2 + wh,
            }
        }
    } else {
        mon
    };
    let hwnd = crate::window::create(!start_window, start)?;
    if !start_window {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                mon.left,
                mon.top,
                mon.right - mon.left,
                mon.bottom - mon.top,
                SWP_NOACTIVATE,
            );
        }
    }
    let (w, h) = (
        (start.right - start.left).max(64) as u32,
        (start.bottom - start.top).max(64) as u32,
    );
    let renderer = Renderer::new(hwnd, w, h)?;
    log::line(&format!("renderer ok {}x{}", w, h));
    unsafe {
        DragAcceptFiles(hwnd, true);
    }
    let decoder = Decoder::spawn_with_policy(hwnd, settings.cache_policy());
    let details_default = settings.details_default;
    let animations = crate::window::animations_enabled();
    let image_anim = settings.image_anim.enabled(animations);
    let (folder, index, needs_scan) = initial_folder(&path, &settings);
    let ui_path = path.clone();
    let start_in_window_env = env_window && settings.start_fullscreen;
    let init_background = settings.background;
    let init_glass_blur = settings.glass_blur;
    let init_image_blur = settings.image_blur;
    let init_formats = settings.formats_mask();
    let init_acrylic_blur = settings.acrylic_blur;
    let init_nav_bar = settings.nav_bar;
    let init_always_on_top = settings.always_on_top;
    let init_cache_policy = settings.cache_policy();

    let app = App {
        hwnd,
        mode: if start_window { Mode::Window } else { Mode::Fullscreen },
        dpi: crate::window::dpi(hwnd),
        path,
        folder,
        index,
        view: View::default(),
        frame: None,
        crop: None,
        tile_ring: crate::tile_ring::TileRing::new(hwnd, init_cache_policy),
        crop_pending: false,
        crop_failed: false,
        crop_key: None,
        image_dims: (0.0, 0.0),
        ui_path,
        ui_index: index,
        ui_dims: (0.0, 0.0),
        ui_rotate: crate::rotate::Support::Unknown,
        ui_has_frame: false,
        prev_hold: false,
        appear_dur: 0.22,
        nav_present_pending: false,
        renderer,
        desk: None,
        glass_bg: None,
        glass_prev: None,
        glass_xfade: 1.0,
        glass_worker: None,
        glass_gen: 0,
        glass_reveal_after_refresh: false,
        img_blur: None,
        img_blur_dims: (0, 0),
        glass_fade: 0.0,
        glass_fade_from: 0.0,
        glass_fade_to: 0.0,
        glass_fade_start: None,
        glass_dragging: false,
        glass_drop_pending: false,
        glass_refresh_at: None,
        glass_refresh_after_cover: false,
        in_toggle: false,
        active: true,
        decoder,
        loupe_decoder: None,
        pano_decoder: None,
        scanner: None,
        gen: 0,
        scan_gen: 0,
        scan_pending: needs_scan,
        scan_deferred: false,
        page: 0,
        pages: 1,
        requested_side: 0,
        rotate_support: crate::rotate::Support::Unknown,
        rot_anim: None,
        inverted: false,
        nav_hold: None,
        nav_anim_scale: 1.0,
        loupe_active: false,
        loupe_pinned: false,
        loupe_shift_held: false,
        loupe_cursor: None,
        loupe_view: None,
        loupe_gen: 0,
        loupe_next: Instant::now(),
        loupe_req: None,
        pano_active: false,
        pano_available: false,
        pano_auto_attempted: false,
        pano_ready: false,
        pano_gen: 0,
        pano_yaw: 0.0,
        pano_pitch: 0.0,
        pano_fov: 75.0_f32.to_radians(),
        pano_fov_target: 75.0_f32.to_radians(),
        pano_auto: false,
        pano_auto_dir: 1.0,
        print_status: None,
        overlay_alpha: 1.0,
        last_input: Instant::now(),
        drag: None,
        error: None,
        pressed_button: None,
        system_bg: false,
        acrylic_look: crate::window::acrylic_look(),
        next_theme_check: Instant::now() + Duration::from_secs(10),
        applied_background: init_background,
        applied_glass_blur: init_glass_blur,
        applied_image_blur: init_image_blur,
        applied_formats: init_formats,
        applied_acrylic_blur: init_acrylic_blur,
        applied_nav_bar: init_nav_bar,
        settings_changed_live: false,
        pan_vel_x: 0.0,
        pan_vel_y: 0.0,
        last_img_blur: Instant::now() - Duration::from_secs(1),
        prefetch: None,
        prefetch_armed: None,
        details_prefetch_armed: None,
        memory_low: false,
        mem_notify: unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification).ok() },
        last_mem_check: Instant::now() - Duration::from_secs(1),
        wuc_blur_pending: None,
        wuc_blur_at: None,
        settings_live_since: Instant::now(),
        inactive_reclaimed: false,
        timer_ms: std::cell::Cell::new(0),
        timer_period: std::cell::Cell::new(false),
        tick_fast_ms: std::cell::Cell::new(8),
        bench_switch_at: None,
        bench_preview_logged: false,
        bench_base_logged: false,
        bench_mem_at: Instant::now(),
        bench_peak_ws: 0,
        bench_peak_tile: 0,
        pointer_moves: 0,
        pointer_frames: 0,
        topmost_override: None,
        last_always_on_top: init_always_on_top,
        prev: None,
        transition: 1.0,
        transition_dur: 0.18,
        prev_refine: false,
        prev_dir: 1.0,
        pending_dir: 1.0,
        zoom_anim: None,
        appear: 0.0,
        closing: None,
        zoom_target: 1.0,
        zoom_anchor: (0.0, 0.0),
        last_tick: Instant::now(),
        hover_button: None,
        pending_click: None,
        pinned_hidden: false,
        pin_anchor: (0.0, 0.0),
        zoom_test: std::env::var_os("MICASA_ZOOMTEST").is_some(),
        toggle_at: None,
        flow: std::env::var_os("MICASA_FLOW").map(|_| (Instant::now(), 0)),
        last_capsule: (0.0, 0.0, 0.0, 0.0),
        menu_open: false,
        menu_hover: None,
        menu_rects: Vec::new(),
        menu_panel: rect(0.0, 0.0, 0.0, 0.0),
        about_open: false,
        about_panel: rect(0.0, 0.0, 0.0, 0.0),
        about_link: None,
        about_close: None,
        help_open: false,
        help_panel: rect(0.0, 0.0, 0.0, 0.0),
        help_close: None,
        load_mark: LoadMark::Idle,
        animations,
        image_anim,
        settings,
        settings_ui: SettingsUi::new(),
        settings_hwnd: None,
        settings_renderer: None,
        show_glass: false,
        codec_support: crate::decode::ExtensionSupport::default(),
        modal_click_swallow: false,
        thumb_worker: None,
        thumbs: HashMap::new(),
        strip_gen: 0,
        film: Filmstrip::new(),
        details_open: details_default,
        last_details_default: details_default,
        details_scroll: 0.0,
        details_max_scroll: 0.0,
        details_gps_hit: None,
        details: None,
        details_key: None,
        details_worker: crate::details::DetailsWorker::spawn(),
        details_req_key: None,
        details_full: false,
        details_view_key: None,
        details_mem: HashMap::new(),
        details_mem_order: VecDeque::new(),
        details_show_gps: false,
        hist_bmp: None,
        details_cache: None,
        details_cache_key: 0,
        prefetched_frame_gen: None,
        tile_load_active: false,
        gif: None,
        codec_prompt: None,
        codec_buttons: Vec::new(),
        zoom_hint: None,
        details_copy_hit: None,
        details_copied: None,
        last_title_click: None,
        dbl_test: std::env::var_os("MICASA_DBLTEST").map(|_| (Instant::now(), 0)),
        anim_logged: 0,
        title_drag: None,
        pending_native_move: None,
        shot_path: std::env::var("MICASA_SHOT").ok(),
        shot_done: false,
        // setting 关闭时已经在窗口模式创建；env 测试仍沿用首帧后切换的旧路径。
        start_in_window: start_in_window_env,
        toggled_once: false,
        cover_pending: None,
        windowed_placement: start_memory.and_then(crate::window::placement_from_memory),
    };

    APP.with(|slot| *slot.borrow_mut() = Some(app));
    if std::env::var_os("MICASA_SETTINGS").is_some() {
        APP.with(|slot| {
            if let Some(app) = slot.borrow_mut().as_mut() {
                app.settings_ui.show();
            }
        });
    }

    if !start_window {
        enter_fullscreen(hwnd, mon);
        log::line("fullscreen set");
    } else {
        if start_maximized {
            if let Some(mem) = start_memory {
                let ok = crate::window::apply_window_memory(hwnd, mem);
                log::line(&format!("windowed start restore maximized ok={ok}"));
            }
        }
        log::line("windowed start");
    }
    let background = APP.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|app| app.settings.background)
            .unwrap_or(BackgroundMode::Acrylic)
    });
    let wuc = APP.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|app| app.renderer.wuc_active())
            .unwrap_or(false)
    });
    let system_bg = crate::window::set_backdrop(hwnd, background, wuc);
    log::line(if system_bg { "system backdrop on" } else { "system backdrop off" });
    APP.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            app.system_bg = system_bg;
            app.apply_topmost();
            let show_wuc = background == BackgroundMode::Acrylic && !app.acrylic_look.use_fallback;
            app.renderer.set_wuc_backdrop(show_wuc);
            let std_dev = (app.settings.acrylic_blur.clamp(0.0, 1.0) * 48.0).max(0.01);
            app.renderer.set_wuc_blur(std_dev);
            app.dpi = crate::window::dpi(hwnd);
            let (cw, ch) = app.client();
            log::line(&format!("startup client {cw}x{ch} dpi={}", app.dpi));
            // 只有实际会显示毛玻璃（含亚克力不可用回退）时才抓整屏底图；默认亚克力/图片模糊/纯色跳过。
            if app.effective_background() == BackgroundMode::Glass {
                let rc = crate::window::client_rect_screen(hwnd);
                if let Some(desk) = crate::backdrop::Desk::capture_screen() {
                    if let Some(snap) = desk.snapshot_for(rc, app.settings.glass_blur) {
                        if let Ok(bmp) = app.renderer.upload(snap.width, snap.height, &snap.pixels) {
                            app.glass_bg = Some(bmp);
                            app.glass_prev = None;
                            app.glass_xfade = 1.0;
                            log::line(&format!("glass bg ok {}x{}", snap.width, snap.height));
                        }
                    }
                    app.desk = Some(desk);
                } else {
                    log::line("glass bg none");
                }
            }
        }
    });
    // 先把背景帧推上屏幕再显示窗口。窗口一显示 DWM 就会合成 DComp 表面，
    // 而交换链在第一次 Present 之前是空表面——那就是打开瞬间的白闪。
    APP.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            app.draw();
        }
    });
    log::line("first frame presented");
    crate::window::show(hwnd);
    log::line(&format!("window shown at {:?}", t_run.elapsed()));
    let hz = unsafe {
        let dc = windows::Win32::Graphics::Gdi::GetDC(None);
        let hz = windows::Win32::Graphics::Gdi::GetDeviceCaps(
            Some(dc),
            windows::Win32::Graphics::Gdi::VREFRESH,
        );
        windows::Win32::Graphics::Gdi::ReleaseDC(None, dc);
        hz.clamp(60, 240) as u32
    };
    log::line(&format!("refresh {hz}Hz"));
    let tick_ms = (1000 / hz).max(4);
    APP.with(|slot| {
        if let Some(app) = slot.borrow().as_ref() {
            app.tick_fast_ms.set(tick_ms);
            app.ensure_fast_tick();
        }
    });

    APP.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            app.open_current();
            if app.scan_pending {
                app.request_scan();
            }
            log::line(&format!("open requested at {:?}", t_run.elapsed()));
        }
    });

    crate::window::message_loop();
    Ok(())
}

fn enter_fullscreen(hwnd: HWND, mon: RECT) {
    crate::window::set_chrome(hwnd, true);
    unsafe {
        // 如果窗口当前是最大化状态，先还原：最大化会带 8px 边框偏移，
        // 直接 SetWindowPos 不会退出该状态，浮层就会贴到屏幕角落。
        if windows::Win32::UI::WindowsAndMessaging::IsZoomed(hwnd).as_bool() {
            crate::log::line("was maximized -> restore");
            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::SW_RESTORE,
            );
        }
    }
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            mon.left,
            mon.top,
            mon.right - mon.left,
            mon.bottom - mon.top,
            SWP_NOACTIVATE,
        );
    }
}

pub fn on_destroy() {
    unsafe { PostQuitMessage(0) };
}

/// 可重入安全：SetWindowPos 会同步派发 WM_SIZE/WM_PAINT，
/// 此时 App 已经被外层借用，直接跳过，避免 RefCell panic。
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|slot| {
        let mut guard = slot.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        Some(f(app))
    })
}

impl App {
    fn client(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        (
            (rc.right - rc.left).max(1) as f32,
            (rc.bottom - rc.top).max(1) as f32,
        )
    }

    fn too_narrow_details(&self) -> bool {
        let (cw, _) = self.client();
        cw < NARROW_DETAILS_WIDTH * self.dpi
    }

    fn too_narrow_film(&self) -> bool {
        let (cw, _) = self.client();
        cw < NARROW_FILM_WIDTH * self.dpi
    }

    fn details_visible(&self) -> bool {
        self.details_open && !self.too_narrow_details()
    }

    fn details_width_for(&self, cw: f32) -> f32 {
        if self.details_open && cw >= NARROW_DETAILS_WIDTH * self.dpi {
            (360.0 * self.dpi).min(cw * 0.45)
        } else {
            0.0
        }
    }

    fn content(&self) -> (f32, f32) {
        let (cw, ch) = self.client();
        (cw - self.details_width_for(cw), ch)
    }

    fn static_crop_path(&self) -> bool {
        let ext = self
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        !matches!(ext.as_str(), "svg" | "svgz" | "gif")
    }

    fn crop_supported(&self) -> bool {
        self.gif.is_none() && self.pages <= 1 && self.static_crop_path()
    }

    fn max_side(&self) -> u32 {
        let (w, h) = self.content();
        // 静态图 base 只解到视口大小，细节交给 crop；动画/SVG 仍多留 1.5 倍。
        let factor = if self.static_crop_path() { 1.0 } else { 1.5 };
        (((w.max(h) as f64) * factor) as u32).clamp(1024, 8192)
    }

    fn effective_background(&self) -> BackgroundMode {
        if self.settings.background == BackgroundMode::Acrylic
            && !self.system_bg
            && !self.renderer.wuc_active()
        {
            BackgroundMode::Glass
        } else {
            self.settings.background
        }
    }

    fn background_is_glass(&self) -> bool {
        self.effective_background() == BackgroundMode::Glass
    }

    fn glass_fade_to(&mut self, target: f32) {
        let target = target.clamp(0.0, 1.0);
        if (self.glass_fade - target).abs() < 0.001 && self.glass_fade_start.is_none() {
            self.glass_fade = target;
            return;
        }
        if (self.glass_fade_to - target).abs() < 0.001 && self.glass_fade_start.is_some() {
            return;
        }
        self.glass_fade_from = self.glass_fade;
        self.glass_fade_to = target;
        self.glass_fade_start = Some(Instant::now());
        self.invalidate();
    }

    fn tick_glass_fade(&mut self, now: Instant) {
        let Some(start) = self.glass_fade_start else {
            return;
        };
        let p = (now.duration_since(start).as_secs_f32() / GLASS_FADE_SECS).clamp(0.0, 1.0);
        let e = ease_in_out_cubic(p);
        self.glass_fade = self.glass_fade_from
            + (self.glass_fade_to - self.glass_fade_from) * e;
        if p >= 1.0 {
            self.glass_fade = self.glass_fade_to;
            self.glass_fade_start = None;
        }
        self.invalidate();
    }

    fn request_glass_refresh(&mut self) -> bool {
        if !self.background_is_glass() {
            return false;
        }
        let rect = crate::window::client_rect_screen(self.hwnd);
        let mut exclude = rect;
        let pad = (16.0 * self.dpi) as i32;
        exclude.left -= pad;
        exclude.top -= pad;
        exclude.right += pad;
        exclude.bottom += pad;
        self.glass_gen = self.glass_gen.wrapping_add(1);
        let gen = self.glass_gen;
        let blur = self.settings.glass_blur;
        let hwnd_raw = self.hwnd.0 as isize;
        let initial_desk = self.desk.take();
        let worker = self
            .glass_worker
            .get_or_insert_with(|| crate::backdrop::GlassWorker::spawn(hwnd_raw, initial_desk));
        worker.request(gen, exclude, rect, blur);
        true
    }

    fn poll_glass_worker(&mut self) {
        let mut results = Vec::new();
        if let Some(w) = self.glass_worker.as_ref() {
            while let Some(r) = w.try_recv() {
                results.push(r);
            }
        }
        for res in results {
            if res.gen != self.glass_gen || !self.background_is_glass() {
                continue;
            }
            let mut updated = false;
            if let Some(snap) = res.snapshot {
                match self.renderer.upload(snap.width, snap.height, &snap.pixels) {
                    Ok(bmp) => {
                        let reveal = self.glass_reveal_after_refresh;
                        self.glass_reveal_after_refresh = false;
                        if reveal || self.glass_fade > 0.5 {
                            // 当前处于压黑阶段（拖放/切全屏/切背景）：直接替换，随后淡入。
                            self.glass_bg = Some(bmp);
                            self.glass_prev = None;
                            self.glass_xfade = 1.0;
                            if reveal {
                                self.glass_fade_to(0.0);
                            }
                        } else if self.glass_bg.is_some() {
                            // 刷新期间继续显示旧底图；新图到达后 0.22s 交叉淡入。
                            self.glass_prev = self.glass_bg.replace(bmp);
                            self.glass_xfade = 0.0;
                        } else {
                            self.glass_bg = Some(bmp);
                            self.glass_prev = None;
                            self.glass_xfade = 1.0;
                        }
                        log::line(&format!(
                            "glass bg updated {}x{} gen={}",
                            snap.width, snap.height, res.gen
                        ));
                        updated = true;
                    }
                    Err(e) => log::line(&format!("glass bg upload failed: {e}")),
                }
            } else {
                log::line("glass refresh: no snapshot");
                if self.glass_reveal_after_refresh {
                    self.glass_reveal_after_refresh = false;
                    self.glass_fade_to(0.0);
                }
            }
            if updated {
                self.invalidate();
            }
        }
    }

    fn update_image_blur(&mut self) {
        if self.effective_background() != BackgroundMode::ImageBlur {
            return;
        }
        // 动画帧不高于 ~12fps 更新背景模糊，避免每帧重算/上传。
        let now = Instant::now();
        if now.duration_since(self.last_img_blur) < Duration::from_millis(80) {
            return;
        }
        self.last_img_blur = now;
        let blur = self.settings.image_blur;
        let snap = self.frame.as_ref().and_then(|frame| {
            crate::backdrop::image_blur_snapshot(&frame.pixels, frame.width, frame.height, blur)
        });
        let Some(snap) = snap else {
            return;
        };
        match self.renderer.upload(snap.width, snap.height, &snap.pixels) {
            Ok(bmp) => {
                self.img_blur = Some(bmp);
                self.img_blur_dims = (snap.width, snap.height);
            }
            Err(e) => log::line(&format!("image blur upload failed: {e}")),
        }
    }

    fn schedule_glass_refresh(&mut self, delay: Duration) {
        if self.background_is_glass() && !self.glass_dragging && !self.in_toggle {
            self.glass_refresh_at = Some(Instant::now() + delay);
        }
    }

    fn begin_window_drag(&mut self) {
        if !self.background_is_glass() {
            return;
        }
        self.glass_dragging = true;
        self.glass_drop_pending = false;
        self.glass_refresh_at = None;
        self.glass_fade_to(1.0);
        log::line("glass drag start");
    }

    fn finish_glass_drop(&mut self) {
        self.glass_drop_pending = false;
        self.glass_reveal_after_refresh = true;
        self.request_glass_refresh();
    }

    fn end_window_drag(&mut self) {
        if !self.glass_dragging {
            return;
        }
        self.glass_dragging = false;
        self.glass_refresh_at = None;
        if !self.background_is_glass() {
            self.glass_drop_pending = false;
            return;
        }
        if self.glass_fade >= 0.999 && self.glass_fade_start.is_none() {
            self.finish_glass_drop();
        } else {
            // 快速拖放时先完成变黑，再替换背景，避免新旧背景在半透明状态下硬切闪烁。
            self.glass_drop_pending = true;
            self.glass_fade_to(1.0);
        }
    }

    fn effective_topmost(&self) -> bool {
        self.mode == Mode::Fullscreen
            || self.topmost_override.unwrap_or(self.settings.always_on_top)
    }

    fn apply_topmost(&self) {
        let top = self.effective_topmost();
        crate::window::set_topmost(self.hwnd, top);
        if let Some(h) = self.settings_hwnd {
            crate::window::set_topmost(h, top);
        }
    }

    fn toggle_topmost_pin(&mut self) {
        if self.mode != Mode::Window {
            return;
        }
        let current = self.topmost_override.unwrap_or(self.settings.always_on_top);
        let next = !current;
        self.topmost_override = if next == self.settings.always_on_top {
            None
        } else {
            Some(next)
        };
        self.apply_topmost();
        log::line(&format!(
            "pin topmost={} override={:?}",
            next, self.topmost_override
        ));
        self.invalidate();
    }

    fn invalidate_settings(&self) {
        if let Some(h) = self.settings_hwnd {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }

    fn toggle_glass_debug(&mut self) {
        if !crate::window::acrylic_supported() {
            return;
        }
        self.show_glass = !self.show_glass;
        log::line(&format!("glass option debug={}", self.show_glass));
        self.invalidate();
        self.invalidate_settings();
    }

    fn draw_settings_window(&mut self) {
        let Some(hwnd) = self.settings_hwnd else {
            return;
        };
        let view_bg = self.effective_background();
        let acrylic_ok = crate::window::acrylic_supported();
        let acrylic_live_blur = self.renderer.wuc_active();
        let Some(renderer) = self.settings_renderer.as_mut() else {
            return;
        };
        let (cw, ch) = renderer.size();
        let dpi = crate::window::dpi(hwnd);
        if renderer.begin().is_err() {
            return;
        }
        self.settings_ui.draw_window(
            renderer,
            &self.settings,
            self.show_glass,
            acrylic_ok,
            view_bg,
            acrylic_live_blur,
            self.codec_support,
            dpi,
            cw as f32,
            ch as f32,
        );
        let _ = renderer.end();
    }

    fn refresh_codec_support(&mut self) {
        let support = crate::decode::extension_support();
        if support != self.codec_support {
            self.codec_support = support;
            log::line(&format!(
                "extensions webp={} heic={} avif={}",
                support.webp, support.heic, support.avif
            ));
            self.invalidate_settings();
        }
    }

    fn open_settings_window(&mut self) {
        self.settings_ui.show();
        self.refresh_codec_support();
        if let Some(h) = self.settings_hwnd {
            let top = self.effective_topmost();
            crate::window::set_topmost(h, top);
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                    h,
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
                );
                let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h);
            }
            self.invalidate_settings();
            return;
        }
        let dpi = self.dpi;
        let w = (560.0 * dpi).round() as i32;
        let work = crate::window::work_area(self.hwnd);
        let max_h = (work.bottom - work.top - (40.0 * dpi) as i32).max(260);
        let h = ((600.0 * dpi).round() as i32).min(max_h);
        let mr = crate::window::window_rect(self.hwnd);
        let mut left = (mr.left + mr.right) / 2 - w / 2;
        let mut top = (mr.top + mr.bottom) / 2 - h / 2;
        left = left.clamp(work.left + 8, (work.right - w - 8).max(work.left));
        top = top.clamp(work.top + 8, (work.bottom - h - 8).max(work.top));
        let rect = RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        };
        let hwnd = match crate::window::create_settings_window(self.hwnd, rect) {
            Ok(h) => h,
            Err(e) => {
                log::line(&format!("settings window FAIL {e}"));
                self.settings_ui.hide();
                return;
            }
        };
        let renderer = match Renderer::new_legacy_shared(hwnd, w as u32, h as u32, &self.renderer) {
            Ok(r) => r,
            Err(_) => match Renderer::new_legacy(hwnd, w as u32, h as u32) {
                Ok(r) => r,
                Err(e) => {
                    log::line(&format!("settings renderer FAIL {e}"));
                    crate::window::close(hwnd);
                    self.settings_ui.hide();
                    return;
                }
            },
        };
        self.settings_hwnd = Some(hwnd);
        self.settings_renderer = Some(renderer);
        let top = self.effective_topmost();
        crate::window::set_topmost(hwnd, top);
        self.draw_settings_window();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
            );
            let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
        }
        log::line("settings window opened");
    }

    fn hide_settings_window(&mut self) {
        if self.settings_changed_live {
            self.apply_settings_commit(SettingsAction::Changed);
        }
        self.settings_ui.hide();
        self.settings_renderer = None;
        if let Some(h) = self.settings_hwnd.take() {
            crate::window::close(h);
        }
        self.invalidate();
    }

    fn settings_mouse_move(&mut self, x: f32, y: f32) {
        if !self.settings_ui.open {
            return;
        }
        let redraw = self.settings_ui.on_move(x, y, &mut self.settings);
        let dirty = self.settings_ui.take_dirty();
        if dirty {
            self.settings_changed_live = true;
            self.apply_settings_live();
        }
        if redraw || dirty {
            self.invalidate_settings();
        }
    }

    fn settings_lbutton_down(&mut self, x: f32, y: f32) {
        if !self.settings_ui.open {
            return;
        }
        let action = self.settings_ui.on_down(x, y, &mut self.settings);
        if action != SettingsAction::None && self.settings_ui.is_adjusting() {
            self.settings_changed_live = true;
            self.apply_settings_live();
        } else {
            self.apply_settings_commit(action);
        }
        self.invalidate_settings();
    }

    fn settings_lbutton_up(&mut self) {
        self.settings_ui.on_up();
        if self.settings_changed_live {
            self.apply_settings_commit(SettingsAction::Changed);
        }
    }

    fn settings_wheel(&mut self, screen: (i32, i32), delta: f32) {
        let Some(h) = self.settings_hwnd else {
            return;
        };
        let mut pt = POINT {
            x: screen.0,
            y: screen.1,
        };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
        }
        let dpi = crate::window::dpi(h);
        if self
            .settings_ui
            .on_wheel(pt.x as f32, pt.y as f32, delta, dpi)
        {
            self.invalidate_settings();
        }
    }

    fn settings_key(&mut self, vk: u16) {
        if vk == 0x71 {
            self.toggle_glass_debug();
            return;
        }
        if vk == VK_ESCAPE.0 {
            if self.settings_ui.cancel_color(&mut self.settings) {
                self.apply_settings_commit(SettingsAction::Changed);
            } else {
                self.hide_settings_window();
            }
        }
    }

    fn set_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.inactive_reclaimed = false;
            if self.memory_low {
                self.memory_low = false;
                if let Some(p) = self.prefetch.as_ref() {
                    p.set_paused(false);
                }
            }
        }
        log::line(&format!("window active={active}"));
        if self.settings.background == BackgroundMode::Acrylic
            && self.system_bg
            && !self.renderer.wuc_active()
        {
            // 亚克力失焦会被 DWM 换成灰色 fallback，立刻盖成深色；重新聚焦再交回材质。
            self.draw();
            crate::window::flush_composition();
        }
        self.invalidate();
    }

    fn sync_wuc_backdrop(&mut self) {
        let show = self.settings.background == BackgroundMode::Acrylic
            && !self.acrylic_look.use_fallback;
        self.renderer.set_wuc_backdrop(show);
    }

    fn refresh_acrylic_look(&mut self) {
        let look = crate::window::acrylic_look();
        if look != self.acrylic_look {
            self.acrylic_look = look;
            self.sync_wuc_backdrop();
            log::line(&format!(
                "acrylic look light={} fallback={}",
                look.light, look.use_fallback
            ));
            self.invalidate();
        }
    }

    fn toggle_panorama(&mut self) {
        self.stop_inertia();
        self.tile_ring.cancel_work();
        self.tile_load_active = false;
        if self.pano_active {
            self.pano_active = false;
            self.pano_auto = false;
            self.pano_ready = false;
            self.pano_gen += 1;
            self.renderer.pano_clear();
            self.invalidate();
            return;
        }
        if !self.pano_available || self.frame.is_none() {
            return;
        }
        self.pano_active = true;
        self.pano_auto = true;
        self.pano_auto_dir = pano_auto_dir(&self.path);
        self.pano_ready = false;
        self.pano_yaw = 0.0;
        self.pano_pitch = 0.0;
        self.pano_fov = 75.0_f32.to_radians();
        self.pano_fov_target = 75.0_f32.to_radians();
        self.pano_gen += 1;
        self.loupe_active = false;
        self.loupe_pinned = false;
        self.loupe_shift_held = false;
        self.loupe_view = None;
        self.pano_next_use_base();
        let dec = self
            .pano_decoder
            .get_or_insert_with(|| Decoder::spawn(self.hwnd));
        dec.request(self.path.clone(), self.pano_gen, 4096, self.page);
        self.last_input = Instant::now();
        self.invalidate();
    }

    fn pano_next_use_base(&mut self) {
        let Some(frame) = &self.frame else { return };
        if frame.pixels.is_empty() {
            return;
        }
        if self
            .renderer
            .pano_set_image(frame.width, frame.height, &frame.pixels)
        {
            self.pano_ready = true;
        }
    }

    fn apply_pano_frame(&mut self, frame: Frame) {
        if frame.gen != self.pano_gen {
            return;
        }
        if frame.preview || frame.width == 0 || frame.height == 0 {
            return;
        }
        if self
            .renderer
            .pano_set_image(frame.width, frame.height, &frame.pixels)
        {
            self.pano_ready = true;
            log::line(&format!(
                "pano texture {}x{}",
                frame.width, frame.height
            ));
            self.invalidate();
        }
    }

    #[allow(dead_code)]
    fn release_crop(&mut self, reason: &str) {
        let was_pending = self.crop_pending;
        if self.crop.take().is_some() {
            crate::log::line(reason);
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        if was_pending
            && matches!(
                self.load_mark,
                LoadMark::Pending { .. } | LoadMark::Spinning { .. }
            )
        {
            self.load_mark = LoadMark::Idle;
        }
        self.crop_pending = false;
        self.crop_failed = false;
        self.crop_key = None;
    }

    fn poll_tile_ring(&mut self) {
        if self.tile_ring.poll(&mut self.renderer) {
            self.invalidate();
            // tile 淡入由 tick 推进，确保有后续帧。
            self.last_input = Instant::now();
        }
    }

    /// 返回当前 tile/mip 层的显示强度：base 已够清晰或视口接近整图时为 0；
    /// 刚超过 base 分辨率时平滑淡入，避免整层切换出现清晰度台阶。
    fn tile_layer_strength(&self) -> f32 {
        let Some(frame) = self.frame.as_ref() else {
            return 0.0;
        };
        if frame.is_preview
            || self.pano_active
            || self.gif.is_some()
            || self.pages > 1
            || !self.static_crop_path()
        {
            return 0.0;
        }
        let (vw, vh) = self.content();
        let (iw, ih) = self.image_dims;
        if iw <= 0.0 || ih <= 0.0 || vw <= 0.0 || vh <= 0.0 {
            return 0.0;
        }
        let z = self.view.zoom;
        if z <= 0.0 {
            return 0.0;
        }
        let screen_w = iw * z;
        let screen_h = ih * z;
        let bw = frame.width as f64 * 1.02;
        let bh = frame.height as f64 * 1.02;
        if screen_w <= bw && screen_h <= bh {
            return 0.0;
        }
        let fit = View::fit_zoom(iw, ih, vw as f64, vh as f64);
        if z <= fit * 1.02 {
            return 0.0;
        }
        let vis_w = vw as f64 / z;
        let vis_h = vh as f64 / z;
        let vx0 = (self.view.cx - vis_w * 0.5).max(0.0);
        let vy0 = (self.view.cy - vis_h * 0.5).max(0.0);
        let vx1 = (self.view.cx + vis_w * 0.5).min(iw);
        let vy1 = (self.view.cy + vis_h * 0.5).min(ih);
        if vx1 <= vx0 || vy1 <= vy0 {
            return 0.0;
        }
        if (vx1 - vx0) / iw > 0.75 && (vy1 - vy0) / ih > 0.75 {
            return 0.0;
        }
        let ratio = (screen_w / (frame.width as f64)).max(screen_h / (frame.height as f64));
        let t = (((ratio - 1.02) / 0.13).clamp(0.0, 1.0)) as f32;
        t * t * (3.0 - 2.0 * t)
    }

    fn update_tile_ring(&mut self) {
        let Some((base_w, base_h, is_preview)) = self
            .frame
            .as_ref()
            .map(|f| (f.width as f64, f.height as f64, f.is_preview))
        else {
            self.tile_ring.cancel_work();
            return;
        };
        if is_preview {
            self.tile_ring.cancel_work();
            return;
        }
        let (vw, vh) = self.content();
        let (iw, ih) = self.image_dims;
        if iw <= 0.0 || ih <= 0.0 || vw <= 0.0 || vh <= 0.0 {
            self.tile_ring.cancel_work();
            return;
        }
        let (z, cx, cy) = if let Some(a) = self.zoom_anim {
            (a.z1, a.cx1, a.cy1)
        } else if (self.zoom_target - self.view.zoom).abs() > 0.0005 {
            let dx = self.zoom_anchor.0 - vw as f64 * 0.5;
            let dy = self.zoom_anchor.1 - vh as f64 * 0.5;
            let ix = self.view.cx + dx / self.view.zoom.max(1e-9);
            let iy = self.view.cy + dy / self.view.zoom.max(1e-9);
            (
                self.zoom_target,
                ix - dx / self.zoom_target.max(1e-9),
                iy - dy / self.zoom_target.max(1e-9),
            )
        } else {
            (self.view.zoom, self.view.cx, self.view.cy)
        };
        if z <= 0.0 {
            self.tile_ring.cancel_work();
            return;
        }
        let screen_w = iw * z;
        let screen_h = ih * z;
        if screen_w <= base_w * 1.02 && screen_h <= base_h * 1.02 {
            self.tile_ring.cancel_work();
            return;
        }
        let fit = View::fit_zoom(iw, ih, vw as f64, vh as f64);
        if z <= fit * 1.02 {
            self.tile_ring.cancel_work();
            return;
        }
        // 惯性滑行中不逐帧发请求，避免解码风暴；等减速后再补齐。
        if self.drag.is_none() {
            let speed_screen = (self.pan_vel_x * self.pan_vel_x
                + self.pan_vel_y * self.pan_vel_y)
                .sqrt()
                * self.view.zoom;
            if speed_screen > 40.0 {
                return;
            }
        }
        let vis_w = vw as f64 / z;
        let vis_h = vh as f64 / z;
        let vx0 = (cx - vis_w * 0.5).max(0.0);
        let vy0 = (cy - vis_h * 0.5).max(0.0);
        let vx1 = (cx + vis_w * 0.5).min(iw);
        let vy1 = (cy + vis_h * 0.5).min(ih);
        if vx1 <= vx0 || vy1 <= vy0 {
            self.tile_ring.cancel_work();
            return;
        }
        if (vx1 - vx0) / iw > 0.75 && (vy1 - vy0) / ih > 0.75 {
            self.tile_ring.cancel_work();
            return;
        }
        // 达到缓存阈值的大图：先一次性后台建磁盘 tile 缓存，建好前不启动 tile worker
        // 并发全解；在线 tile 请求随后全部命中磁盘缓存，避免每块重复解整图。
        let pixels = iw.ceil() as u64 * ih.ceil() as u64;
        let policy = self.settings.cache_policy();
        if policy.should_cache(crate::decode::cache_class(&self.path), pixels) {
            if crate::tilecache::is_building(&self.path)
                || crate::tilecache::recently_failed(&self.path)
            {
                self.tile_ring.cancel_work();
                return;
            }
            let orientation = crate::files::exif_orientation(&self.path);
            if crate::tilecache::lookup(&self.path, orientation).is_none() {
                crate::decode::spawn_cache_builder(self.hwnd, self.path.clone());
                self.tile_ring.cancel_work();
                return;
            }
        }
        let nx = (iw.ceil() as u32).div_ceil(crate::tile_ring::TILE);
        let ny = (ih.ceil() as u32).div_ceil(crate::tile_ring::TILE);
        let make_key = |tx: u32, ty: u32| -> Option<crate::tile_ring::TileKey> {
            if tx >= nx || ty >= ny {
                return None;
            }
            let x = tx * crate::tile_ring::TILE;
            let y = ty * crate::tile_ring::TILE;
            let w = (iw.ceil() as u32 - x).min(crate::tile_ring::TILE);
            let h = (ih.ceil() as u32 - y).min(crate::tile_ring::TILE);
            if w > 0 && h > 0 {
                Some(crate::tile_ring::TileKey {
                    x,
                    y,
                    w,
                    h,
                    level: 0,
                })
            } else {
                None
            }
        };

        // 当前可见视口内的 tile（Tier 0）。
        let vtx0 = ((vx0.floor() as i64).max(0) / crate::tile_ring::TILE as i64) as u32;
        let vty0 = ((vy0.floor() as i64).max(0) / crate::tile_ring::TILE as i64) as u32;
        let vtx1 = ((vx1.ceil() as i64 - 1).max(0) / crate::tile_ring::TILE as i64) as u32;
        let vty1 = ((vy1.ceil() as i64 - 1).max(0) / crate::tile_ring::TILE as i64) as u32;
        let mut visible_keys = Vec::new();
        for ty in vty0..=vty1.min(ny.saturating_sub(1)) {
            for tx in vtx0..=vtx1.min(nx.saturating_sub(1)) {
                if let Some(k) = make_key(tx, ty) {
                    visible_keys.push(k);
                }
            }
        }

        // 拖动/惯性方向：用实际 view 中心移动速度（图像坐标/秒），
        // 拖动中来自 drag.vx/vy，松手后来自 pan_vel。
        let view_vel = if let Some(d) = self.drag.as_ref() {
            (
                -d.vx / self.view.zoom.max(1e-9),
                -d.vy / self.view.zoom.max(1e-9),
            )
        } else {
            (self.pan_vel_x, self.pan_vel_y)
        };
        let vel_len = (view_vel.0 * view_vel.0 + view_vel.1 * view_vel.1).sqrt();
        let screen_speed = vel_len * z;
        let has_dir = screen_speed > 30.0 && vel_len > 1e-6;
        let dir = if has_dir {
            (view_vel.0 / vel_len, view_vel.1 / vel_len)
        } else {
            (0.0, 0.0)
        };
        // 至少前瞻约 0.85 个 tile，保证缓慢拖动也能识别拖动方向前方那一圈。
        let pred_shift = if has_dir {
            (vel_len * 0.12).max(crate::tile_ring::TILE as f64 * 0.85)
        } else {
            0.0
        };
        let pred_cx = (cx + dir.0 * pred_shift).clamp(0.0, iw);
        let pred_cy = (cy + dir.1 * pred_shift).clamp(0.0, ih);
        let pred_x0 = (pred_cx - vis_w * 0.5).max(0.0);
        let pred_y0 = (pred_cy - vis_h * 0.5).max(0.0);
        let pred_x1 = (pred_cx + vis_w * 0.5).min(iw);
        let pred_y1 = (pred_cy + vis_h * 0.5).min(ih);

        // 视口外扩环：外圈里预测视口覆盖的算前瞻（Tier 1），其余 Tier 2。
        let tight = self.tile_ring.tight_memory();
        let ring_extra = if tight { 0u32 } else { 1u32 };
        let mut mx0 = ring_extra;
        let mut mx1 = ring_extra;
        let mut my0 = ring_extra;
        let mut my1 = ring_extra;
        if has_dir {
            if (dir.0 * z) > 20.0 { mx1 += 1; } else if (dir.0 * z) < -20.0 { mx0 += 1; }
            if (dir.1 * z) > 20.0 { my1 += 1; } else if (dir.1 * z) < -20.0 { my0 += 1; }
        }
        let tx0 = ((vx0.floor() as i64 / crate::tile_ring::TILE as i64) - mx0 as i64).max(0) as u32;
        let ty0 = ((vy0.floor() as i64 / crate::tile_ring::TILE as i64) - my0 as i64).max(0) as u32;
        let tx1 = ((vx1.ceil() as i64 - 1).max(0) / crate::tile_ring::TILE as i64 + mx1 as i64) as u32;
        let ty1 = ((vy1.ceil() as i64 - 1).max(0) / crate::tile_ring::TILE as i64 + my1 as i64) as u32;
        let mut forward_keys = Vec::new();
        let mut outer_keys = Vec::new();
        for ty in ty0..=ty1.min(ny.saturating_sub(1)) {
            for tx in tx0..=tx1.min(nx.saturating_sub(1)) {
                let Some(k) = make_key(tx, ty) else { continue };
                if tx >= vtx0 && tx <= vtx1 && ty >= vty0 && ty <= vty1 {
                    continue; // 已在 visible_keys
                }
                let kx0 = k.x as f64;
                let ky0 = k.y as f64;
                let kx1 = kx0 + k.w as f64;
                let ky1 = ky0 + k.h as f64;
                let in_pred = has_dir
                    && kx0 < pred_x1
                    && kx1 > pred_x0
                    && ky0 < pred_y1
                    && ky1 > pred_y0;
                if in_pred {
                    forward_keys.push(k);
                } else {
                    outer_keys.push(k);
                }
            }
        }

        // 可见层内：拖动时沿移动方向的前缘优先，否则按中心距离；绝不排到外圈后面。
        visible_keys.sort_by(|a, b| {
            let score = |k: &crate::tile_ring::TileKey| -> (f64, f64) {
                let kx = k.x as f64 + k.w as f64 * 0.5;
                let ky = k.y as f64 + k.h as f64 * 0.5;
                let dx = kx - cx;
                let dy = ky - cy;
                let dist = dx * dx + dy * dy;
                if has_dir {
                    (-(dx * dir.0 + dy * dir.1), dist)
                } else {
                    (dist, 0.0)
                }
            };
            score(a).partial_cmp(&score(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        forward_keys.sort_by(|a, b| {
            let da = {
                let kx = a.x as f64 + a.w as f64 * 0.5;
                let ky = a.y as f64 + a.h as f64 * 0.5;
                (kx - pred_cx).powi(2) + (ky - pred_cy).powi(2)
            };
            let db = {
                let kx = b.x as f64 + b.w as f64 * 0.5;
                let ky = b.y as f64 + b.h as f64 * 0.5;
                (kx - pred_cx).powi(2) + (ky - pred_cy).powi(2)
            };
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        outer_keys.sort_by(|a, b| {
            let da = {
                let kx = a.x as f64 + a.w as f64 * 0.5;
                let ky = a.y as f64 + a.h as f64 * 0.5;
                (kx - cx).powi(2) + (ky - cy).powi(2)
            };
            let db = {
                let kx = b.x as f64 + b.w as f64 * 0.5;
                let ky = b.y as f64 + b.h as f64 * 0.5;
                (kx - cx).powi(2) + (ky - cy).powi(2)
            };
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        // 按当前目标缩放计算 LOD；绘制需要 floor/ceil 两级做连续混合。
        // 先请求较粗一级（解码更快、可先整体平滑覆盖），再请求细一级。
        let lod = (-z.max(1e-9).log2()).max(0.0) as f32;
        let l0 = lod.floor() as u32;
        let frac = (lod - l0 as f32).clamp(0.0, 1.0);
        let l1 = if frac > 0.02 { l0.saturating_add(1) } else { l0 };
        let expand = |srcs: &[crate::tile_ring::TileKey]| -> Vec<crate::tile_ring::TileKey> {
            if srcs.is_empty() {
                return Vec::new();
            }
            let mut out = Vec::with_capacity(srcs.len() * if l1 != l0 { 2 } else { 1 });
            if l1 != l0 {
                for k in srcs {
                    out.push(crate::tile_ring::TileKey {
                        x: k.x,
                        y: k.y,
                        w: k.w,
                        h: k.h,
                        level: l1,
                    });
                }
            }
            for k in srcs {
                out.push(crate::tile_ring::TileKey {
                    x: k.x,
                    y: k.y,
                    w: k.w,
                    h: k.h,
                    level: l0,
                });
            }
            out
        };
        let visible_levels = expand(&visible_keys);
        let forward_levels = expand(&forward_keys);
        let outer_levels = expand(&outer_keys);
        let mut keys = Vec::with_capacity(
            visible_levels.len() + forward_levels.len() + outer_levels.len(),
        );
        keys.extend_from_slice(&visible_levels);
        keys.extend_from_slice(&forward_levels);
        keys.extend_from_slice(&outer_levels);
        let missing = self.tile_ring.set_dirty_used(&keys, &visible_levels);
        if log::bench_enabled() && !missing.is_empty() {
            let miss_vis = missing.iter().filter(|k| visible_levels.contains(k)).count();
            let first = missing.first();
            log::line(&format!(
                "bench tile_plan lod={:.2} visible_levels={} forward={} outer={} missing={} miss_visible={} first={:?}",
                lod,
                visible_levels.len(),
                forward_levels.len(),
                outer_levels.len(),
                missing.len(),
                miss_vis,
                first.map(|k| (k.x, k.y, k.level))
            ));
        }
        let path = self.path.clone();
        let page = self.page;
        self.tile_ring
            .request(&path, page, &keys, &visible_levels, missing);
    }

    #[allow(dead_code)]
    fn update_crop(&mut self) {
        let (base_w, base_h, preview) = match &self.frame {
            Some(f) => (f.width as f64, f.height as f64, f.is_preview),
            None => return,
        };
        if preview {
            return;
        }
        let (vw, vh) = self.content();
        let (iw, ih) = self.image_dims;
        let z = self.view.zoom;
        if iw <= 0.0 || ih <= 0.0 || vw <= 0.0 || vh <= 0.0 || z <= 0.0 {
            return;
        }
        let screen_w = iw * z;
        let screen_h = ih * z;
        if screen_w <= base_w * 1.02 && screen_h <= base_h * 1.02 {
            self.release_crop("crop released (base sharp)");
            return;
        }
        // fit 及以下只显示 base：这时 crop 会是整张图，重解码一遍毫无收益。
        let fit = View::fit_zoom(iw, ih, vw as f64, vh as f64);
        if z <= fit * 1.02 {
            self.release_crop("crop released (fit)");
            return;
        }
        if self.crop_pending || self.crop_failed {
            return;
        }

        let vis_w = vw as f64 / z;
        let vis_h = vh as f64 / z;
        let vx0 = (self.view.cx - vis_w * 0.5).max(0.0);
        let vy0 = (self.view.cy - vis_h * 0.5).max(0.0);
        let vx1 = (self.view.cx + vis_w * 0.5).min(iw);
        let vy1 = (self.view.cy + vis_h * 0.5).min(ih);
        if vx1 <= vx0 || vy1 <= vy0 {
            return;
        }
        // 视口仍然覆盖大部分图像时不动 crop；等真正放大到局部再解。
        if (vx1 - vx0) / iw > 0.75 && (vy1 - vy0) / ih > 0.75 {
            self.release_crop("crop released (whole image visible)");
            return;
        }
        if let Some(c) = &self.crop {
            let density_ok = c.zoom >= 0.999 || z <= c.zoom * 1.1;
            let covers = c.x <= vx0 + 0.5
                && c.y <= vy0 + 0.5
                && c.x + c.w >= vx1 - 0.5
                && c.y + c.h >= vy1 - 0.5;
            if density_ok && covers {
                return;
            }
        }

        // 比视口多留一圈：短幅平移直接复用，不必每次重新解码。
        // 对大 progressive 图尤其值：WIC 反正要走完整扫描，多解一圈更划算。
        let margin = (vis_w.max(vis_h) * 0.35).clamp(128.0, 1024.0);
        let cx0 = (vx0 - margin).max(0.0).floor();
        let cy0 = (vy0 - margin).max(0.0).floor();
        let cx1 = (vx1 + margin).min(iw).ceil();
        let cy1 = (vy1 + margin).min(ih).ceil();
        let cw = ((cx1 - cx0).round() as u32).max(2);
        let ch = ((cy1 - cy0).round() as u32).max(2);
        let source_long = cw.max(ch) as f64;
        let target_long = ((source_long * z).round() as u32)
            .min(source_long as u32)
            .clamp(64, 4096);
        let key = (cx0 as u32, cy0 as u32, cw, ch, target_long);
        if self.crop_key == Some(key) {
            return;
        }
        self.crop_key = Some(key);
        self.crop_pending = true;
        self.begin_load();
        crate::log::line(&format!(
            "crop request at {},{} {}x{} target={} zoom={:.3}",
            cx0 as u32, cy0 as u32, cw, ch, target_long, z
        ));
        self.decoder.crop(
            self.path.clone(),
            self.gen,
            CropRect {
                x: cx0 as u32,
                y: cy0 as u32,
                w: cw,
                h: ch,
            },
            target_long,
            self.page,
        );
    }

    fn begin_close(&mut self) {
        if self.closing.is_some() {
            return;
        }
        self.stop_nav_hold();
        self.remember_window_now();
        if self.settings_hwnd.is_some() {
            self.hide_settings_window();
        }
        self.closing = Some(Instant::now());
        log::line("close requested");
        self.settings.save();
        log::flush();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TICK);
        }
        if let Some((h, _)) = self.cover_pending.take() {
            crate::window::hide_cover(h);
        }
        crate::window::cloak(self.hwnd, false);
        // 不再等 160ms 淡出：关窗必须先把窗口销毁，然后硬终止进程，
        // 避开 ExitProcess/DLL detach 在大图纹理上卡住。
        crate::window::close(self.hwnd);
        unsafe {
            PostQuitMessage(0);
        }
        crate::hard_exit(0);
    }

    fn open_path(&mut self, path: PathBuf) {
        let (folder, index, needs_scan) = initial_folder(&path, &self.settings);
        self.scan_gen += 1;
        self.nav_anim_scale = 1.0;
        self.path = path;
        self.folder = folder;
        self.index = index;
        self.scan_pending = needs_scan;
        self.prefetch_armed = None;
        self.details_prefetch_armed = None;
        self.strip_gen += 1;
        self.thumb_set_gen();
        self.thumbs.clear();
        self.film.scroll = 0.0;
        self.film.target = 0.0;
        self.film.center_pending = true;
        self.prev = None;
        self.transition = 1.0;
        self.appear = 0.0;
        self.closing = None;
        self.open_current();
        if needs_scan {
            self.request_scan();
        }
    }

    fn request_scan(&mut self) {
        self.scan_gen += 1;
        self.scan_pending = true;
        // 首帧上屏前不启动扫描线程，避免和首屏解码抢磁盘/CPU。
        if self.frame.is_none() {
            self.scan_deferred = true;
            return;
        }
        self.start_scan_now();
    }

    fn start_scan_now(&mut self) {
        self.scan_deferred = false;
        let scanner = self
            .scanner
            .get_or_insert_with(|| Scanner::spawn(self.hwnd));
        scanner.request(self.scan_gen, self.path.clone(), self.settings.clone());
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn thumb_set_gen(&mut self) {
        if let Some(tw) = self.thumb_worker.as_ref() {
            tw.set_gen(self.strip_gen);
        }
    }

    fn thumb_request(&mut self, path: PathBuf, target: u32) {
        let gen = self.strip_gen;
        let hwnd = self.hwnd;
        let tw = self
            .thumb_worker
            .get_or_insert_with(|| ThumbWorker::spawn(hwnd, gen));
        tw.request(gen, path, target);
    }

    fn apply_scan(&mut self, res: ScanResult) {
        self.scan_pending = false;
        self.prefetch_armed = None;
        self.details_prefetch_armed = None;
        if res.folder.is_empty() {
            log::line("scan returned empty; keep single-file list");
            return;
        }
        let mut folder = res.folder;
        // 用户可能在扫描期间已经翻到别的文件，按当前路径重新定位。
        let current = self.path.clone();
        if !folder.iter().any(|p| files::same_path(p, &current)) {
            folder.push(current.clone());
            files::sort_paths(&mut folder);
        }
        let index = folder
            .iter()
            .position(|p| files::same_path(p, &current))
            .unwrap_or(res.index.min(folder.len().saturating_sub(1)));
        self.folder = folder;
        self.index = index;
        self.strip_gen += 1;
        self.thumb_set_gen();
        self.thumbs.clear();
        self.film.scroll = 0.0;
        self.film.target = 0.0;
        self.film.center_pending = true;
        log::line(&format!(
            "scan applied n={} index={}",
            self.folder.len(),
            self.index
        ));
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn open_current(&mut self) {
        crate::tilecache::cancel_builds();
        self.gen += 1;
        if self.details_open {
            let path = self.path.clone();
            let key = crate::details::cache_key(&path);
            if !self.details_mem.contains_key(&key)
                && self.details_req_key.as_ref() != Some(&key)
            {
                self.details_req_key = Some(key);
                self.details_worker.request(path);
            }
        }
        self.pan_vel_x = 0.0;
        self.pan_vel_y = 0.0;
        self.prefetch_armed = None;
        self.details_prefetch_armed = None;
        self.tile_ring.reset(&mut self.renderer);
        // 翻页时保留上一帧，避免解码跟不上时整张图消失。
        let scale = self.nav_anim_scale.clamp(0.0, 1.0);
        if let Some(frame) = self.frame.take() {
            self.prev = Some(frame);
            self.prev_refine = true;
            self.prev_hold = true;
            self.transition = 1.0;
            self.appear_dur = (0.22 * scale).max(0.01);
            // 第一下可以保留过渡；长按进入第二张起直接瞬时切换，
            // 避免慢机/连续解码时动画把图片吃掉。
            self.appear = if scale < 0.999 { 1.0 } else { 0.0 };
            self.anim_logged = 0;
        } else if self.prev.is_none() {
            self.appear_dur = 0.22;
            self.appear = 0.0;
            self.anim_logged = 0;
        } else if scale < 0.999 {
            self.appear = 1.0;
            self.appear_dur = 0.01;
        }
        self.crop = None;
        self.crop_pending = false;
        self.crop_failed = false;
        self.crop_key = None;
        self.rot_anim = None;
        self.inverted = false;
        self.loupe_active = false;
        self.loupe_pinned = false;
        self.loupe_shift_held = false;
        self.loupe_view = None;
        self.loupe_req = None;
        self.loupe_gen += 1;
        if self.pano_active || self.pano_ready {
            self.renderer.pano_clear();
        }
        self.pano_active = false;
        self.pano_available = false;
        self.pano_auto_attempted = false;
        self.pano_ready = false;
        self.pano_gen += 1;
        self.error = None;
        self.load_mark = LoadMark::Pending {
            since: Instant::now(),
        };
        self.tile_load_active = false;
        self.requested_side = 0;
        self.gif = None;
        self.codec_prompt = None;
        self.codec_buttons.clear();
        self.help_open = false;
        self.page = 0;
        self.pages = 1;
        self.last_input = Instant::now();
        self.overlay_alpha = 1.0;
        log::line(&format!(
            "folder n={} index={}",
            self.folder.len(),
            self.index
        ));
        let side = self.max_side();
        if log::bench_enabled() {
            self.bench_switch_at = Some(Instant::now());
            self.bench_preview_logged = false;
            self.bench_base_logged = false;
        }
        self.decoder.request(self.path.clone(), self.gen, side, 0);
        // 邻居低清预览命中：
        // - 常规切图作为首帧占位，随后升级 base；
        // - 第一下方向键（nav_hold steps==0）且预览分辨率不低于普通 base 时，
        //   直接作为主帧上屏，降低首帧延迟；长按第二张起仍严格跳过预览。
        self.prefetched_frame_gen = None;
        // 长按连翻从第二张起（steps>0）严格跳过预览，保留当前清晰画面；
        // 第一下方向键允许用已预取的低清预览作为正常过渡占位。
        let allow = match self.nav_hold {
            None => true,
            Some(h) if h.steps == 0 => true,
            _ => false,
        };
        if allow {
            if let Some(p) = self.prefetch_lookup(&self.path.clone()) {
                let frame = Frame {
                    gen: self.gen,
                    refine: false,
                    preview: true,
                    width: p.width,
                    height: p.height,
                    disp_w: p.disp_w,
                    disp_h: p.disp_h,
                    full_side: p.full_side,
                    has_alpha: p.has_alpha,
                    anim: None,
                    anim_meta: None,
                    page: 0,
                    pages: 1,
                    rotate: p.rotate,
                    crop: None,
                    pixels: p.pixels,
                };
                self.prefetched_frame_gen = Some(self.gen);
                self.apply_frame(frame);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn prefetch_lookup(&mut self, path: &std::path::Path) -> Option<crate::prefetch::Preview> {
        let prefetch = self.prefetch.as_ref()?;
        let hit = prefetch.lookup(path);
        if hit.is_some() {
            log::line(&format!("prefetch hit {}", path.display()));
        }
        hit
    }

    fn prefetch_invalidate(&mut self, path: &std::path::Path) {
        if let Some(p) = self.prefetch.as_ref() {
            p.invalidate(path);
        }
        self.prefetch_armed = None;
        self.details_prefetch_armed = None;
    }

    fn apply_frame(&mut self, mut frame: Frame) {
        if frame.gen != self.gen {
            return;
        }
        if !self.decoder.is_latest(frame.gen) {
            return;
        }
        if let Some(c) = frame.crop {
            if self.crop_key.is_none() {
                log::line("ignore stale crop");
                return;
            }
            let zoom = frame.width as f64 / c.w.max(1) as f64;
            match self
                .renderer
                .upload(frame.width, frame.height, &frame.pixels)
            {
                Ok(bitmap) => {
                    self.crop = Some(CropLoaded {
                        bitmap,
                        x: c.x as f64,
                        y: c.y as f64,
                        w: c.w as f64,
                        h: c.h as f64,
                        zoom,
                    });
                    self.crop_pending = false;
                    self.crop_failed = false;
                    self.settle_load(Instant::now());
                    log::line(&format!(
                        "crop {}x{} at {},{} {}x{} zoom={:.3}",
                        frame.width, frame.height, c.x, c.y, c.w, c.h, zoom
                    ));
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                }
                Err(message) => {
                    self.crop_pending = false;
                    self.crop_failed = true;
                    self.load_mark = LoadMark::Failed;
                    log::line(&format!("crop upload failed: {message}"));
                }
            }
            return;
        }
        self.page = frame.page;
        self.pages = frame.pages.max(1);
        let anim = frame.anim.take();
        let anim_meta = frame.anim_meta.take();
        // 长按连翻时，预览帧只有 192×90，铺满屏幕就是一团糊；
        // 保留上一张清晰的图，等主图到达再替换。
        if frame.preview
            && self.nav_hold.is_some()
            && self.prev.is_some()
            && self.prefetched_frame_gen != Some(frame.gen)
        {
            log::line("skip preview during nav hold");
            return;
        }
        if frame.preview && self.prefetched_frame_gen == Some(frame.gen) && self.frame.is_some() {
            log::line("skip low-res preview after prefetched base");
            return;
        }
        // 预览帧只是占位，主图/精修帧才算加载完成
        let settles_load = !frame.preview;
        let first = self.frame.is_none();
        let was_preview = self.frame.as_ref().map(|f| f.is_preview).unwrap_or(false);

        // 布局永远按原图尺寸，位图只是这个矩形里的内容
        let disp = (frame.disp_w as f64, frame.disp_h as f64);
        let shrink_alpha_png = frame.has_alpha
            && matches!(
                self.path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .as_deref(),
                Some("png") | Some("apng")
            );

        if !first {
            if frame.refine {
                if self.prev.is_none() {
                    self.prev = self.frame.take();
                }
                self.prev_refine = true;
                self.transition = 0.0;
                self.transition_dur = 0.14;
            } else if self.image_anim || was_preview {
                let scale = self.nav_anim_scale.clamp(0.0, 1.0);
                let base = if was_preview { NAV_TRANSITION_PREVIEW } else { NAV_TRANSITION_BASE };
                if scale >= NAV_TRANSITION_MIN / base {
                    self.prev = self.frame.take();
                    // 缩略图 -> 主图：同一矩形交叉淡入；翻页：带位移
                    self.prev_refine = was_preview;
                    self.prev_dir = self.pending_dir;
                    self.transition = 0.0;
                    self.transition_dur = base * scale;
                } else {
                    // 长按超过 2 秒：不再创建切换动画，新图直接上屏
                    self.prev = None;
                    self.transition = 1.0;
                }
            }
        }
        crate::log::line(&format!(
            "apply {}x{} refine={} zoom={:.4} display_h={:.0}",
            frame.width,
            frame.height,
            frame.refine,
            self.view.zoom,
            self.image_dims.1 * self.view.zoom
        ));
        if frame.rotate != crate::rotate::Support::Unknown {
            self.rotate_support = frame.rotate;
        }
        let need_hist = self.details_open && (first || was_preview);
        let hist = if need_hist {
            let analysis = sample_pixels(&frame.pixels);
            histogram(&analysis)
        } else {
            Vec::new()
        };
        match self
            .renderer
            .upload(frame.width, frame.height, &frame.pixels)
        {
            Ok(bitmap) => {
                if log::bench_enabled() {
                    if let Some(t0) = self.bench_switch_at {
                        let ms = t0.elapsed().as_secs_f64() * 1000.0;
                        if frame.preview && !self.bench_preview_logged {
                            self.bench_preview_logged = true;
                            log::line(&format!("bench preview_ms={ms:.1} {}x{}", frame.width, frame.height));
                        }
                        if !frame.preview && !self.bench_base_logged {
                            self.bench_base_logged = true;
                            log::line(&format!("bench base_ms={ms:.1} {}x{}", frame.width, frame.height));
                        }
                    }
                }
                let anim_first_bitmap = if anim_meta.is_some() {
                    Some(bitmap.clone())
                } else {
                    None
                };
                let details_target = first || was_preview;
                let new_hist = if details_target && self.details_open {
                    if hist.is_empty() {
                        None
                    } else {
                        let buf = hist_pixels(&hist);
                        self.renderer.upload(256, 128, &buf).ok()
                    }
                } else {
                    None
                };
                // 详情/EXIF 在后台线程加载，避免属性系统慢时卡 UI。
                let details_pending = if details_target && self.details_open {
                    Some((
                        self.path.clone(),
                        self.gen,
                        disp.0 as u32,
                        disp.1 as u32,
                    ))
                } else {
                    None
                };
                // 大图只保留 GPU 纹理；旋转/图片模糊需要时再解。小图保留 CPU 像素方便即时旋转。
                let keep_cpu = frame.pixels.len() <= 32 * 1024 * 1024
                    || self.effective_background() == BackgroundMode::ImageBlur;
                let stored_pixels = if keep_cpu {
                    frame.pixels
                } else {
                    std::sync::Arc::new(Vec::new())
                };
                self.frame = Some(Loaded {
                    bitmap,
                    width: frame.width,
                    height: frame.height,
                    full_side: frame.full_side,
                    is_preview: frame.preview,
                    has_alpha: frame.has_alpha,
                    hist,
                    pixels: stored_pixels,
                });
                self.update_image_blur();
                self.image_dims = disp;
                self.pano_available = self.image_dims.0 >= 2048.0
                    && self.image_dims.1 > 0.0
                    && ((self.image_dims.0 / self.image_dims.1) - 2.0).abs() < 0.08;
                if self.pano_active && !self.pano_available {
                    self.pano_active = false;
                    self.pano_ready = false;
                }
                if self.pano_available
                    && !self.pano_auto_attempted
                    && !self.pano_active
                {
                    self.pano_auto_attempted = true;
                    self.toggle_panorama();
                }
                log::line(&format!(
                    "frame {} {}x{}",
                    frame.gen, frame.width, frame.height
                ));
                self.requested_side = frame.width.max(frame.height);
                if first && self.prev_hold {
                    // 新图已经上传，旧图占位结束；新图从 appear=0 开始放大/淡入。
                    self.prev = None;
                    self.prev_hold = false;
                    self.transition = 1.0;
                }
                if details_target {
                    self.ui_path = self.path.clone();
                    self.ui_index = self.index;
                    self.ui_dims = disp;
                    self.ui_rotate = self.rotate_support;
                    self.ui_has_frame = true;
                    if self.details_open {
                        self.details_scroll = 0.0;
                        self.details_show_gps = false;
                        self.hist_bmp = new_hist;
                        if let Some((path, gen, w, h)) = details_pending {
                            self.show_current_details(&path, gen, (w, h));
                        }
                    } else {
                        self.details = None;
                        self.details_key = None;
                        self.details_req_key = None;
                        self.details_full = false;
                        self.details_view_key = None;
                        self.hist_bmp = None;
                    }
                    self.film.center_pending = true;
                }
                if self.scan_deferred && self.frame.is_some() {
                    self.start_scan_now();
                }
                let (vw, vh) = self.content();
                if first {
                    let (iw, ih) = self.image_dims;
                    let (vwf, vhf) = (vw as f64, vh as f64);
                    let fit = View::fit_zoom(iw, ih, vwf, vhf);
                    match self.settings.open_zoom {
                        OpenZoom::Smart => {
                            let mut z = View::smart_zoom(iw, ih, vwf, vhf);
                            if shrink_alpha_png && (z - fit).abs() < 0.01 {
                                z = fit * 0.5;
                            }
                            self.view.set_zoom_centered(z, iw, ih);
                            self.zoom_target = z;
                            self.zoom_anchor = (vwf * 0.5, vhf * 0.5);
                            log::line(&format!(
                                "open smart {:.4} (fit {:.4}) dims {:.0}x{:.0}",
                                z, fit, iw, ih
                            ));
                        }
                        OpenZoom::Fit => {
                            let mut z = fit;
                            if shrink_alpha_png {
                                z *= 0.5;
                            }
                            self.view.set_zoom_centered(z, iw, ih);
                            self.zoom_target = z;
                        }
                        OpenZoom::Actual => {
                            if self.image_anim {
                                self.view.reset_fit(iw, ih, vwf, vhf);
                            } else {
                                self.view.set_zoom_centered(1.0, iw, ih);
                            }
                            self.zoom_target = 1.0;
                            self.zoom_anchor = (vwf * 0.5, vhf * 0.5);
                        }
                    }
                    if !self.image_anim {
                        self.appear = 1.0;
                    }
                    if std::env::var_os("MICASA_TOGGLE").is_some() && !self.toggled_once {
                        self.toggled_once = true;
                        self.toggle_mode();
                        self.toggle_mode();
                        if let Some(p) = std::env::var_os("MICASA_SHOT2") {
                            self.shot_path = Some(p.to_string_lossy().to_string());
                            self.shot_done = false;
                        }
                    }
                    if std::env::var_os("MICASA_TOGGLE_DELAY").is_some() && self.toggle_at.is_none()
                    {
                        self.toggle_at = Some(Instant::now() + Duration::from_millis(1500));
                    }
                    if std::env::var_os("MICASA_ZOOM100").is_some() {
                        self.zoom_target = 1.0;
                        self.zoom_anchor = (vw as f64 * 0.5, vh as f64 * 0.5);
                    }
                    if self.zoom_test {
                        // 调试：自动放大到 4 倍，触发精修
                        self.zoom_target = self.view.zoom * 4.0;
                        self.zoom_anchor = (vw as f64 * 0.5, vh as f64 * 0.5);
                    }
                }
                if settles_load {
                    self.settle_load(Instant::now());
                }
                self.gif = None;
                if let Some(meta) = anim_meta {
                    let total = meta.total.max(1) as usize;
                    let frame_bytes = meta.width as u64 * meta.height as u64 * 4;
                    let ring = total > 512
                        || frame_bytes.saturating_mul(total as u64) > 256 * 1024 * 1024;
                    let mut frames = vec![None; total];
                    frames[0] = anim_first_bitmap;
                    let mut delays = meta.delays.clone();
                    if delays.len() != total {
                        delays.resize(total, 60);
                    }
                    let first_delay = delays[0].max(20);
                    crate::log::line(&format!(
                        "anim start streaming frames={} loops={} ring={} {}x{}",
                        total, meta.loops, ring, meta.width, meta.height
                    ));
                    self.gif = Some(GifPlayback {
                        frames,
                        delays,
                        loops: meta.loops,
                        loops_done: 0,
                        index: 0,
                        next: Instant::now() + Duration::from_millis(first_delay as u64),
                        playing: true,
                        total,
                        ring,
                        cycle: 0,
                        width: meta.width,
                        height: meta.height,
                        restart_pending: false,
                    });
                    self.decoder.anim_ack(self.gen, 0, 0);
                } else if let Some(a) = anim {
                    let total_bytes = a.frames.len() as u64 * a.width as u64 * a.height as u64 * 4;
                    if total_bytes > 256 * 1024 * 1024 || a.frames.len() > 512 {
                        log::line(&format!("anim skipped: too large {} frames {}MB", a.frames.len(), total_bytes / 1048576));
                    } else if a.frames.len() == a.delays.len() && !a.frames.is_empty() {
                        let mut frames: Vec<Option<Bitmap>> = Vec::with_capacity(a.frames.len());
                        for px in &a.frames {
                            match self.renderer.upload(a.width, a.height, px) {
                                Ok(b) => frames.push(Some(b)),
                                Err(_) => {
                                    frames.clear();
                                    break;
                                }
                            }
                        }
                        if frames.len() == a.frames.len() {
                            let first_delay = a.delays[0].max(20);
                            let total = frames.len();
                            crate::log::line(&format!(
                                "anim start frames={} loops={}",
                                total,
                                a.loops
                            ));
                            self.gif = Some(GifPlayback {
                                frames,
                                delays: a.delays,
                                loops: a.loops,
                                loops_done: 0,
                                index: 0,
                                next: Instant::now() + Duration::from_millis(first_delay as u64),
                                playing: true,
                                total,
                                ring: false,
                                cycle: 0,
                                width: a.width,
                                height: a.height,
                                restart_pending: false,
                            });
                        }
                    }
                }
                self.error = None;
                self.codec_prompt = None;
                self.codec_buttons.clear();
                self.nav_present_pending = self.nav_hold.is_some();
                crate::log::line("uploaded");
                if self.start_in_window && !self.toggled_once {
                    self.toggled_once = true;
                    self.toggle_mode();
                }
            }
            Err(e) => {
                self.error = Some(format!("显示失败: {e}"));
                self.load_mark = LoadMark::Failed;
                log::line("mark fail (upload)");
            }
        }
        self.last_input = Instant::now();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// 胶囊里实际显示的按钮 id。旋转不可用时不留空位。
    fn capsule_buttons(&self) -> Vec<u8> {
        let mut ids = vec![0u8];
        if self.ui_rotate == crate::rotate::Support::Supported && !self.pano_active {
            ids.push(1);
            ids.push(2);
        }
        if self.mode == Mode::Window {
            ids.push(7);
        }
        if self.ui_has_frame {
            ids.push(6);
        }
        if !self.too_narrow_details() {
            ids.push(3);
        }
        ids.extend_from_slice(&[4, 5]);
        ids
    }

    fn layout(&self) -> Layout {
        let (cw, ch) = self.client();
        let (vw, _) = self.content();
        let d = self.dpi;
        let n = self.capsule_buttons().len() as f32;
        let capsule_w = (CAPSULE_PAD * 2.0 + n * 26.0) * d;
        let capsule_h = CAPSULE_H * d;
        let capsule = rect(cw - 12.0 * d - capsule_w, 6.0 * d, capsule_w, capsule_h);
        let arrows = (40.0 * d, ch * 0.5);
        Layout {
            title_h: TITLE_H * d,
            capsule,
            left_arrow: (24.0 * d + 20.0 * d, arrows.1),
            right_arrow: (vw - 24.0 * d - 20.0 * d, arrows.1),
            arrow_r: 20.0 * d,
        }
    }

    fn image_screen_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.frame.as_ref()?;
        let (vw, vh) = self.content();
        let (x, y, w, h) =
            self.view
                .image_rect(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        let mut origin = POINT::default();
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut origin);
        }
        Some((origin.x as f64 + x, origin.y as f64 + y, w, h))
    }

    /// 把当前窗口模式的位置/大小/最大化状态写进 INI。
    fn remember_window_now(&mut self) {
        if !self.settings.remember_window || self.mode != Mode::Window {
            return;
        }
        let Some(mem) = crate::window::current_window_memory(self.hwnd) else {
            return;
        };
        if self.settings.window_memory == Some(mem) {
            return;
        }
        self.settings.window_memory = Some(mem);
        self.settings.save();
        crate::log::line(&format!(
            "window memory saved {}x{} at {},{} show={}",
            mem.right - mem.left,
            mem.bottom - mem.top,
            mem.left,
            mem.top,
            mem.show
        ));
    }

    fn toggle_mode(&mut self) {
        self.stop_inertia();
        // 主窗口是 WS_EX_NOREDIRECTIONBITMAP + DComp：换尺寸、切 topmost 时
        // 交换链会有一两帧没有内容，窗口透明就等于直接透出桌面。先抓一张
        // 当前屏幕盖在最前面，等新帧稳定上屏后再撤掉。
        let t0 = Instant::now();
        self.in_toggle = true;
        if let Some((h, _)) = self.cover_pending.take() {
            crate::window::hide_cover(h);
            crate::window::flush_composition();
        }
        let cover = crate::window::show_cover(crate::window::monitor_rect(self.hwnd));
        crate::log::line(&format!(
            "cover ok={} {}ms",
            cover.is_some(),
            t0.elapsed().as_millis()
        ));
        crate::window::flush_composition();
        // 有快照时主窗口不用藏：快照在最上面，几何变化和空交换链都被它挡住，
        // 失败时最差也只是多显示一帧旧画面，不会露出桌面。
        crate::window::cloak(self.hwnd, cover.is_none());
        crate::window::flush_composition();
        match self.mode {
            Mode::Fullscreen => {
                let remembered = if self.settings.remember_window {
                    self.settings.window_memory
                } else {
                    None
                };
                let mut restored = false;
                if let Some(mem) = remembered {
                    if crate::window::apply_window_memory(self.hwnd, mem) {
                        restored = true;
                        crate::log::line("toggle -> window restore remembered");
                    }
                }
                if !restored {
                    if let Some(placement) = self.windowed_placement {
                        // 没有跨重启记忆时，至少恢复本次进入全屏前的窗口。
                        restored = unsafe { SetWindowPlacement(self.hwnd, &placement).is_ok() };
                        if restored {
                            crate::log::line("toggle -> window restore placement");
                        }
                    }
                }
                if !restored {
                    // 第一次从全屏切窗口：按图片位置自适应（没有历史窗口可恢复）。
                    let work = crate::window::work_area(self.hwnd);
                    let (x, y, w, h) = match self.image_screen_rect() {
                        Some(r) => r,
                        None => (
                            work.left as f64,
                            work.top as f64,
                            (work.right - work.left) as f64 * 0.6,
                            (work.bottom - work.top) as f64 * 0.6,
                        ),
                    };
                    let wi = (work.right - work.left) as f64;
                    let hi = (work.bottom - work.top) as f64;
                    let big = std::env::var_os("MICASA_WINBIG").is_some();
                    let (mut ww, wh) = if big {
                        // 调试用：窗口铺满工作区，照片四周留出边距观察亚克力
                        (wi, hi)
                    } else {
                        let scale = (wi / w).min(hi / h).min(1.0);
                        ((w * scale).max(320.0), (h * scale).max(240.0))
                    };
                    if self.details_visible() && !big {
                        ww = (ww + (320.0 * self.dpi) as f64).min(wi);
                    }
                    let cx = x + w * 0.5;
                    let cy = y + h * 0.5;
                    let left = (cx - ww * 0.5).clamp(
                        work.left as f64,
                        (work.right as f64 - ww).max(work.left as f64),
                    );
                    let top = (cy - wh * 0.5).clamp(
                        work.top as f64,
                        (work.bottom as f64 - wh).max(work.top as f64),
                    );

                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd,
                            Some(HWND_NOTOPMOST),
                            left as i32,
                            top as i32,
                            ww as i32,
                            wh as i32,
                            SWP_NOACTIVATE,
                        );
                    }
                    crate::log::line(&format!("toggle -> window {}x{}", ww, wh));
                }
                self.pinned_hidden = false;
                self.mode = Mode::Window;
                let (cw, ch) = self.client();
                let _ = self.renderer.resize(cw as u32, ch as u32);
                let (vw, vh) = self.content();
                if self.details_open {
                    self.view
                        .reset_fit(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
                    self.zoom_target = self.view.zoom;
                } else {
                    // 窗口正好包住图片：居中
                    self.view.cx = self.image_dims.0 * 0.5;
                    self.view.cy = self.image_dims.1 * 0.5;
                }
            }
            Mode::Window => {
                // 进入全屏前保存窗口位置/大小/最大化状态，回来时原样恢复。
                self.remember_window_now();
                let mut placement = WINDOWPLACEMENT {
                    length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                if unsafe { GetWindowPlacement(self.hwnd, &mut placement) }.is_ok() {
                    self.windowed_placement = Some(placement);
                    crate::log::line("toggle -> fullscreen saved placement");
                }
                let mon = crate::window::monitor_rect(self.hwnd);
                enter_fullscreen(self.hwnd, mon);
                self.pinned_hidden = false;
                self.mode = Mode::Fullscreen;
                self.dpi = crate::window::dpi(self.hwnd);
                let (cw, ch) = self.client();
                let _ = self.renderer.resize(cw as u32, ch as u32);
                let (vw, vh) = self.content();
                // 回到全屏一律重新 fit，保证和第一次打开是同一个样子
                self.view
                    .reset_fit(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
                self.zoom_target = self.view.zoom;
            }
        }
        let (cw, ch) = self.client();
        log::line(&format!(
            "mode {} client {cw}x{ch} dpi={}",
            if self.mode == Mode::Window {
                "window"
            } else {
                "fullscreen"
            },
            self.dpi
        ));
        // enter_fullscreen 会把主窗口提到 topmost，可能跑到快照上面；
        // 快照必须保持最前，否则主窗口空一帧就会透出桌面。
        if let Some(h) = cover {
            crate::window::raise_cover(h);
        }
        self.apply_topmost();
        let wuc_active = self.renderer.wuc_active();
        self.system_bg = crate::window::set_backdrop(
            self.hwnd,
            self.settings.background,
            wuc_active,
        );
        if self.background_is_glass() {
            // 切换几何时先压黑，等遮挡快照撤掉后再抓新尺寸的背景。
            self.glass_fade = 1.0;
            self.glass_fade_from = 1.0;
            self.glass_fade_to = 1.0;
            self.glass_fade_start = None;
            self.glass_drop_pending = false;
            self.glass_refresh_at = None;
            self.glass_refresh_after_cover = true;
        }
        // 先按新几何画一帧并提交，DWM 合成完成后再取消 cloak
        self.draw();
        crate::window::flush_composition();
        crate::window::cloak(self.hwnd, false);
        crate::window::flush_composition();
        // 快照不立刻销毁：新交换链的第一帧要过几个合成周期才真正稳定，
        // 提前撤掉就会闪一帧空白。交给 tick 延迟清理。
        self.cover_pending = cover.map(|h| (h, Instant::now()));
        self.in_toggle = false;
        crate::log::line(&format!("toggle done in {}ms", t0.elapsed().as_millis()));
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// 整体插值到目标缩放：起点和终点都算好，避免中途被夹紧拉扯出现方向反转。
    fn animate_to_zoom(&mut self, z1: f64, anchor: Option<(f64, f64)>) {
        self.stop_inertia();
        let (vw, vh) = self.content();
        let (iw, ih) = self.image_dims;
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let mut cx1 = self.view.cx;
        let mut cy1 = self.view.cy;
        let mut anchor_path = None;
        if let Some((ax, ay)) = anchor {
            let dx = ax - vw as f64 * 0.5;
            let dy = ay - vh as f64 * 0.5;
            let ix = self.view.cx + dx / self.view.zoom;
            let iy = self.view.cy + dy / self.view.zoom;
            // 缩小也全程钉住鼠标下的图像点，不再在终点归中；
            // fit 只决定比例，位置由缩放锚点决定。
            anchor_path = Some((ix, iy, dx, dy));
            cx1 = ix - dx / z1;
            cy1 = iy - dy / z1;
        }
        let target = View {
            zoom: z1,
            cx: cx1,
            cy: cy1,
        };

        log::line(&format!(
            "zoom anim {:.4}->{:.4}  c ({:.0},{:.0})->({:.0},{:.0})",
            self.view.zoom, target.zoom, self.view.cx, self.view.cy, target.cx, target.cy
        ));

        self.zoom_anim = Some(ZoomAnim {
            z0: self.view.zoom,
            z1: target.zoom,
            cx0: self.view.cx,
            cy0: self.view.cy,
            cx1: target.cx,
            cy1: target.cy,
            start: None,
            anchor: anchor_path,
            ease: ZoomEase::Out,
            dur: 0.26,
            screen: None,
        });
        self.zoom_target = target.zoom;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// 平滑回到图像正中。zoom 和位置走同一条 ease-out 曲线，
    /// 终点是目标比例 + 图像中心，不再先钉鼠标锚点、最后再跳过去。
    fn animate_to_center(&mut self, z1: f64) {
        self.stop_inertia();
        let (iw, ih) = self.image_dims;
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let target = View {
            zoom: z1,
            cx: iw * 0.5,
            cy: ih * 0.5,
        };
        log::line(&format!(
            "zoom anim center {:.4}->{:.4}  c ({:.0},{:.0})->({:.0},{:.0})",
            self.view.zoom, target.zoom, self.view.cx, self.view.cy, target.cx, target.cy
        ));
        self.zoom_anim = Some(ZoomAnim {
            z0: self.view.zoom,
            z1: target.zoom,
            cx0: self.view.cx,
            cy0: self.view.cy,
            cx1: target.cx,
            cy1: target.cy,
            start: None,
            anchor: None,
            ease: ZoomEase::Smooth,
            dur: 0.32,
            screen: None,
        });
        self.zoom_target = target.zoom;
        self.invalidate();
    }

    /// 双击回 fit：屏幕空间 Hermite。
    /// 起点速度等于“以双击点为中心缩小”的速度，终点精确落在 fit 中央。
    fn animate_return_to_fit(&mut self, x: f64, y: f64, z1: f64) {
        self.stop_inertia();
        let (vw, vh) = self.content();
        let (iw, ih) = self.image_dims;
        let z0 = self.view.zoom;
        let (vwf, vhf) = (vw as f64, vh as f64);
        if iw <= 0.0 || ih <= 0.0 || vwf <= 0.0 || vhf <= 0.0 || z1 <= 0.0 {
            return;
        }
        if z0 <= z1 + 1e-6 {
            self.animate_to_center(z1);
            return;
        }
        let vc = (vwf * 0.5, vhf * 0.5);
        let p0 = (
            vc.0 + (iw * 0.5 - self.view.cx) * z0,
            vc.1 + (ih * 0.5 - self.view.cy) * z0,
        );
        let q = (
            self.view.cx + (x - vc.0) / z0,
            self.view.cy + (y - vc.1) / z0,
        );
        // 点在黑边里时没有可锚定的图像点，退回中心动画。
        if q.0 < 0.0 || q.0 > iw || q.1 < 0.0 || q.1 > ih {
            self.animate_to_center(z1);
            return;
        }
        let z_slope = (z1 - z0) * ease_responsive_slope0();
        let m0 = (
            -(q.0 - iw * 0.5) * z_slope,
            -(q.1 - ih * 0.5) * z_slope,
        );
        log::line(&format!(
            "zoom anim fit {:.4}->{:.4} p0=({:.0},{:.0}) p1=({:.0},{:.0}) m0=({:.0},{:.0}) q=({:.0},{:.0})",
            z0, z1, p0.0, p0.1, vc.0, vc.1, m0.0, m0.1, q.0, q.1
        ));
        self.zoom_anim = Some(ZoomAnim {
            z0,
            z1,
            cx0: self.view.cx,
            cy0: self.view.cy,
            cx1: iw * 0.5,
            cy1: ih * 0.5,
            start: None,
            anchor: None,
            ease: ZoomEase::Responsive,
            dur: 0.34,
            screen: Some(ScreenPath {
                p0,
                p1: vc,
                m0,
                iw,
                ih,
                vw: vwf,
                vh: vhf,
            }),
        });
        self.zoom_target = z1;
        self.invalidate();
    }

    fn navigate(&mut self, delta: isize) -> bool {
        // 第一下保留过渡；长按从第二张起直接硬切，不再让任何淡入/位移动画
        // 参与，避免慢机连续解码时旧帧或新帧被动画吃掉。
        self.nav_anim_scale = match self.nav_hold {
            Some(h) if h.steps > 0 => 0.0,
            _ => 1.0,
        };
        // 多页 TIFF：先在文件内部翻页，到边界再切文件
        if self.pages > 1 {
            let next = self.page as isize + delta;
            if next >= 0 && next < self.pages as isize {
                log::line(&format!("page {} -> {} of {}", self.page, next, self.pages));
                self.pending_dir = delta as f32;
                self.go_page(next as u32);
                return true;
            }
        }
        if self.folder.len() < 2 {
            return false;
        }
        let len = self.folder.len() as isize;
        let next = if self.settings.wrap {
            (self.index as isize + delta).rem_euclid(len) as usize
        } else {
            (self.index as isize + delta).clamp(0, len - 1) as usize
        };
        if next == self.index {
            return false;
        }
        log::line(&format!("navigate {} -> {} n={}", self.index, next, len));
        self.pending_dir = delta as f32;
        self.index = next;
        self.path = self.folder[next].clone();
        // 等新帧真正上屏后再移动底片条，避免画面没变、选中项先跑。
        // 当前项优先：丢掉旧位置排队中的缩略图请求，已加载的仍保留。
        self.strip_gen += 1;
        self.thumb_set_gen();
        self.open_current();
        true
    }

    fn press_nav(&mut self, dir: isize) {
        if self.nav_hold.map(|h| h.dir == dir).unwrap_or(false) {
            return;
        }
        let now = Instant::now();
        self.nav_hold = Some(NavHold {
            dir,
            start: now,
            next: now,
            awaiting_frame: false,
            wait_since: now,
            steps: 0,
        });
        if self.navigate(dir) {
            if let Some(h) = &mut self.nav_hold {
                h.steps = 1;
                h.awaiting_frame = true;
                h.wait_since = now;
                h.next = now + nav_hold_interval(0.0);
            }
        } else {
            self.nav_hold = None;
        }
    }

    fn release_nav(&mut self, dir: isize) {
        if self.nav_hold.map(|h| h.dir == dir).unwrap_or(false) {
            self.nav_hold = None;
        }
    }

    fn stop_nav_hold(&mut self) {
        if self.nav_hold.is_some() {
            self.nav_hold = None;
        }
    }

    fn tick_nav_hold(&mut self, now: Instant) {
        let Some(h) = self.nav_hold else { return };
        if now < h.next {
            return;
        }
        // 上一张的主帧还没上屏时先不切，否则每次都会把解码中的 gen 作废，
        // 解码器永远追不上，画面就会停住。解码线程正在处理当前 gen 时
        // 必须继续等（大图可能好几秒）；只有解码器空闲超时或硬超时才放行。
        if h.awaiting_frame {
            let waited = now.duration_since(h.wait_since);
            if self.decoder.is_busy_for(self.gen) {
                if waited < NAV_WAIT_HARD_TIMEOUT {
                    return;
                }
                log::line("nav hold decoder hard timeout");
            } else if waited < NAV_WAIT_TIMEOUT {
                return;
            }
            log::line("nav hold frame timeout");
        }
        let dir = h.dir;
        let start = h.start;
        if self.navigate(dir) {
            if let Some(h) = &mut self.nav_hold {
                h.steps = h.steps.saturating_add(1);
                h.awaiting_frame = true;
                h.wait_since = now;
                h.next = now + nav_hold_interval(now.duration_since(start).as_secs_f32());
            }
        } else {
            self.nav_hold = None;
        }
    }

    fn note_nav_frame(&mut self) {
        if let Some(h) = &mut self.nav_hold {
            h.awaiting_frame = false;
        }
    }

    fn go_page(&mut self, page: u32) {
        if page == self.page || page >= self.pages {
            return;
        }
        self.gen += 1;
        self.stop_inertia();
        self.tile_ring.reset(&mut self.renderer);
        self.tile_load_active = false;
        self.page = page;
        self.inverted = false;
        self.loupe_active = false;
        self.loupe_pinned = false;
        self.loupe_shift_held = false;
        self.loupe_view = None;
        self.loupe_req = None;
        self.loupe_gen += 1;
        if self.pano_active || self.pano_ready {
            self.renderer.pano_clear();
        }
        self.pano_active = false;
        self.pano_auto_attempted = false;
        self.pano_ready = false;
        self.pano_gen += 1;
        self.crop = None;
        self.crop_pending = false;
        self.crop_failed = false;
        self.crop_key = None;
        self.error = None;
        self.codec_prompt = None;
        self.codec_buttons.clear();
        self.load_mark = LoadMark::Pending {
            since: Instant::now(),
        };
        self.requested_side = 0;
        let side = self.max_side();
        self.decoder
            .request(self.path.clone(), self.gen, side, page);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn show_zoom_hint(&mut self) {
        self.zoom_hint = Some((self.zoom_target, Instant::now()));
    }

    fn zoom_step(&mut self, factor: f64) {
        self.stop_inertia();
        let (vw, vh) = self.content();
        let fit = View::fit_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        self.zoom_anim = None;
        self.zoom_target = (self.zoom_target * factor).clamp(min_zoom(fit), max_zoom(fit));
        self.zoom_anchor = (vw as f64 * 0.5, vh as f64 * 0.5);
        self.show_zoom_hint();
        self.invalidate();
    }

    fn advance_gif(&mut self, now: Instant) {
        let Some(mut g) = self.gif.take() else { return };
        if !g.playing || g.total == 0 || g.delays.is_empty() {
            self.gif = Some(g);
            return;
        }
        let active =
            unsafe { !IsIconic(self.hwnd).as_bool() && GetForegroundWindow() == self.hwnd };
        let cur_delay = g.delays.get(g.index).copied().unwrap_or(100).max(20);
        if !active {
            g.next = now + Duration::from_millis(cur_delay as u64);
            self.gif = Some(g);
            return;
        }
        if now < g.next {
            self.gif = Some(g);
            return;
        }
        let len = g.total;
        let wrapping = g.index + 1 >= len;
        // 循环次数耗尽：停在最后一帧（与原行为一致）。
        if wrapping && g.loops != 0 && g.loops_done.saturating_add(1) >= g.loops {
            g.playing = false;
            self.gif = Some(g);
            return;
        }
        let next_idx = if wrapping { 0 } else { g.index + 1 };
        if g.frames.get(next_idx).and_then(|f| f.as_ref()).is_none() {
            if wrapping && g.ring {
                // 有界环已淘汰开头帧：请后台从源文件重新流式解一轮，停在最后一帧等待。
                if !g.restart_pending {
                    g.cycle = g.cycle.wrapping_add(1);
                    g.restart_pending = true;
                    self.decoder.anim_restart(self.gen, g.cycle);
                }
                g.next = now + Duration::from_millis(25);
                self.gif = Some(g);
                self.ensure_fast_tick();
                return;
            }
            // 后续帧还在流式解码/上传：停在当前帧等它就绪，不阻塞 UI。
            g.next = now + Duration::from_millis(12);
            self.gif = Some(g);
            self.ensure_fast_tick();
            return;
        }
        if wrapping {
            g.loops_done = g.loops_done.saturating_add(1);
        }
        g.index = next_idx;
        g.restart_pending = false;
        let delay = g.delays.get(g.index).copied().unwrap_or(100).max(20);
        g.next = now + Duration::from_millis(delay as u64);
        let mut recycle = Vec::new();
        if g.ring {
            let total = g.total;
            let cur = g.index;
            for (i, slot) in g.frames.iter_mut().enumerate().take(total) {
                if slot.is_some() {
                    let fwd = (i + total - cur) % total;
                    let bwd = (cur + total - i) % total;
                    if fwd > 4 && bwd > 1 {
                        if let Some(bmp) = slot.take() {
                            recycle.push(bmp);
                        }
                    }
                }
            }
        }
        let cycle = g.cycle;
        let idx = g.index;
        self.gif = Some(g);
        let (w, h) = self
            .gif
            .as_ref()
            .map(|g| (g.width, g.height))
            .unwrap_or((1, 1));
        for bmp in recycle {
            self.renderer.recycle_bitmap(w, h, bmp);
        }
        self.decoder.anim_ack(self.gen, cycle, idx as u32);
        self.ensure_fast_tick();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_anim_frame(
        &mut self,
        gen: u64,
        cycle: u32,
        index: u32,
        width: u32,
        height: u32,
        delay: u32,
        has_alpha: bool,
        pixels: Vec<u8>,
    ) {
        if gen != self.gen || !self.decoder.is_latest(gen) {
            crate::bufpool::release(pixels);
            return;
        }
        let Some(g) = self.gif.as_ref() else {
            crate::bufpool::release(pixels);
            return;
        };
        if cycle != g.cycle || index as usize >= g.total {
            crate::bufpool::release(pixels);
            return;
        }
        let bmp = match self.renderer.upload(width, height, &pixels) {
            Ok(b) => b,
            Err(e) => {
                crate::log::line(&format!("anim upload failed: {e}"));
                crate::bufpool::release(pixels);
                return;
            }
        };
        crate::bufpool::release(pixels);
        if has_alpha {
            if let Some(f) = self.frame.as_mut() {
                f.has_alpha = true;
            }
        }
        let mut old = None;
        if let Some(g) = self.gif.as_mut() {
            if cycle == g.cycle && (index as usize) < g.frames.len() {
                old = g.frames[index as usize].replace(bmp);
                if delay > 0 && (index as usize) < g.delays.len() {
                    g.delays[index as usize] = delay;
                }
                if index == 0 {
                    g.restart_pending = false;
                }
            }
        }
        if let Some(old) = old {
            self.renderer.recycle_bitmap(width, height, old);
        }
        self.invalidate();
    }

    fn copy_details(&mut self) {
        let mut text = String::new();
        let name = self
            .ui_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        text.push_str(&name);
        text.push('\n');
        text.push_str(&format!(
            "{} x {} ({:.1} MP)\n",
            self.ui_dims.0 as u32,
            self.ui_dims.1 as u32,
            self.ui_dims.0 * self.ui_dims.1 / 1e6
        ));
        if let Some(details) = &self.details {
            for sec in &details.sections {
                text.push('\n');
                text.push_str(sec.title);
                text.push('\n');
                for (label, value) in &sec.rows {
                    text.push_str(&format!("{label}: {value}\n"));
                }
            }
            if self.details_show_gps && !details.gps.is_empty() {
                text.push_str(&format!("\n{}\n", crate::i18n::t("位置", "Location")));
                for (label, value) in &details.gps {
                    text.push_str(&format!("{label}: {value}\n"));
                }
            }
        }
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if OpenClipboard(Some(self.hwnd)).is_err() {
                return;
            }
            let _ = EmptyClipboard();
            let bytes = wide.len() * 2;
            if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let p = GlobalLock(h);
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, p as *mut u8, bytes);
                    let _ = GlobalUnlock(h);
                    let _ = SetClipboardData(13, Some(HANDLE(h.0)));
                }
            }
            let _ = CloseClipboard();
        }
        self.details_copied = Some(Instant::now());
    }

    fn open_store(&mut self, product: &str) {
        let store = format!("ms-windows-store://pdp/?ProductId={product}");
        if shell_open(&store) {
            log::line(&format!("store link opened {product}"));
            return;
        }
        let web = format!("https://apps.microsoft.com/detail/{product}");
        let _ = shell_open(&web);
        log::line(&format!("store link fallback to web {product}"));
    }

    fn toggle_details(&mut self) {
        if !self.details_open && self.too_narrow_details() {
            return;
        }
        self.set_details(!self.details_open);
    }

    fn set_details(&mut self, open: bool) {
        if self.details_open == open {
            return;
        }
        let (ovw, ovh) = self.content();
        let fit_old = View::fit_zoom(self.image_dims.0, self.image_dims.1, ovw as f64, ovh as f64);
        let was_fit = (self.view.zoom - fit_old).abs() < 1e-4;
        self.details_open = open;
        if !open {
            self.details = None;
            self.details_key = None;
            self.details_req_key = None;
            self.details_full = false;
            self.details_view_key = None;
            self.hist_bmp = None;
            self.details_cache = None;
        }
        log::line(if open {
            "details open"
        } else {
            "details close"
        });
        self.details_scroll = 0.0;
        self.details_gps_hit = None;
        self.details_copy_hit = None;
        self.hist_bmp = None;
        self.gif = None;
        self.codec_prompt = None;
        self.codec_buttons.clear();
        let (vw, vh) = self.content();
        if self.frame.is_some() && was_fit {
            let z = View::fit_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
            if self.image_anim {
                self.animate_to_zoom(z, None);
            } else {
                self.view
                    .reset_fit(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
                self.zoom_target = self.view.zoom;
            }
        }
        if open {
            self.ensure_details();
        }
        self.film.center_pending = true;
        self.last_input = Instant::now();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn details_mem_get(&mut self, key: &DetailsCacheKey) -> Option<Details> {
        let value = self.details_mem.get(key).cloned()?;
        if let Some(pos) = self.details_mem_order.iter().position(|k| k == key) {
            self.details_mem_order.remove(pos);
        }
        self.details_mem_order.push_back(key.clone());
        Some(value)
    }

    fn details_mem_put(&mut self, key: DetailsCacheKey, value: Details) {
        if !self.details_mem.contains_key(&key) {
            while self.details_mem.len() >= DETAILS_MEM_CACHE_MAX {
                let Some(old) = self.details_mem_order.pop_front() else {
                    break;
                };
                self.details_mem.remove(&old);
            }
            self.details_mem_order.push_back(key.clone());
        }
        self.details_mem.insert(key, value);
    }

    fn details_mem_forget(&mut self, path: &std::path::Path) {
        self.details_mem
            .retain(|(p, _, _), _| !files::same_path(p, path));
        self.details_mem_order
            .retain(|(p, _, _)| !files::same_path(p, path));
    }

    /// 当前帧真正上屏时切换到该图的详情：缓存命中立即显示完整详情；
    /// 未命中先用同步文件信息占位并立即发后台请求，绝不保留上一张详情。
    fn show_current_details(&mut self, path: &std::path::Path, gen: u64, dims: (u32, u32)) {
        let path = path.to_path_buf();
        let key = crate::details::cache_key(&path);
        self.details_view_key = Some(key.clone());
        let same = self.details_key.as_ref() == Some(&(path.clone(), gen));
        if same && self.details_full {
            if let Some(d) = self.details.take() {
                self.details = Some(crate::details::attach_dims(d, dims));
            }
            return;
        }
        if same && !self.details_full {
            if let Some(d) = self.details.take() {
                self.details = Some(crate::details::attach_dims(d, dims));
            }
        } else if let Some(base) = self.details_mem_get(&key) {
            self.details = Some(crate::details::attach_dims(base, dims));
            self.details_key = Some((path.clone(), gen));
            self.details_full = true;
            self.details_req_key = None;
            return;
        } else {
            let base = crate::details::load_file(&path);
            self.details = Some(crate::details::attach_dims(base, dims));
            self.details_key = Some((path.clone(), gen));
            self.details_full = false;
        }
        if self.details_req_key.as_ref() != Some(&key) {
            self.details_req_key = Some(key);
            self.details_worker.request(path);
        }
    }

    fn ensure_details(&mut self) {
        if !self.details_open || self.frame.is_none() {
            return;
        }
        let path = self.path.clone();
        let gen = self.gen;
        let dims = (self.image_dims.0 as u32, self.image_dims.1 as u32);
        let same = self.details_key.as_ref() == Some(&(path.clone(), gen));
        if same && self.details_full {
            self.details_view_key = Some(crate::details::cache_key(&path));
            return;
        }
        if !same {
            self.hist_bmp = None;
        }
        self.show_current_details(&path, gen, dims);
    }

    fn poll_details_worker(&mut self) {
        while let Some((key, details)) = self.details_worker.try_recv() {
            // 任何结果都进入内存缓存（供再次切回/邻居预取命中），但只有
            // 与当前已上屏图片严格匹配时才允许替换面板内容，避免串图。
            self.details_mem_put(key.clone(), details.clone());
            if !self.details_open || self.frame.is_none() {
                continue;
            }
            if self.details_view_key.as_ref() != Some(&key) {
                continue;
            }
            let dims = (self.ui_dims.0 as u32, self.ui_dims.1 as u32);
            self.details = Some(crate::details::attach_dims(details, dims));
            self.details_key = Some((self.path.clone(), self.gen));
            self.details_full = true;
            if self.details_req_key.as_ref() == Some(&key) {
                self.details_req_key = None;
            }
            self.invalidate();
        }
    }

    fn ensure_hist(&mut self) {
        if !self.details_open || self.hist_bmp.is_some() {
            return;
        }
        let Some(frame) = &self.frame else {
            return;
        };
        let hist = if frame.hist.is_empty() {
            let analysis = sample_pixels(&frame.pixels);
            histogram(&analysis)
        } else {
            frame.hist.clone()
        };
        if hist.is_empty() {
            return;
        }
        let buf = hist_pixels(&hist);
        if let Ok(b) = self.renderer.upload(256, 128, &buf) {
            self.hist_bmp = Some(b);
        }
    }

    fn base_zoom(&self) -> f64 {
        let (vw, vh) = self.content();
        let fit = View::fit_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        match self.settings.open_zoom {
            OpenZoom::Smart => {
                View::smart_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64)
            }
            _ => fit,
        }
    }

    fn open_index(&mut self, idx: usize) {
        if idx >= self.folder.len() || idx == self.index {
            return;
        }
        self.pending_dir = if idx > self.index { 1.0 } else { -1.0 };
        self.nav_anim_scale = 1.0;
        self.index = idx;
        self.path = self.folder[idx].clone();
        self.strip_gen += 1;
        self.thumb_set_gen();
        self.open_current();
    }

    fn invalidate(&self) {
        self.ensure_fast_tick();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn ensure_fast_tick(&self) {
        let fast = self.tick_fast_ms.get().max(4);
        if self.timer_ms.get() != fast {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_TICK, fast, None);
            }
            self.timer_ms.set(fast);
        }
        if !self.timer_period.get() {
            unsafe {
                timeBeginPeriod(1);
            }
            self.timer_period.set(true);
        }
    }

    fn update_tick_schedule(&mut self, now: Instant) {
        // 最小化时完全停表；恢复由 WM_SIZE 重新唤醒。
        if unsafe { IsIconic(self.hwnd).as_bool() } {
            if self.timer_ms.replace(0) != 0 {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_TICK);
                }
            }
            if self.timer_period.replace(false) {
                unsafe {
                    timeEndPeriod(1);
                }
            }
            return;
        }
        let fg = unsafe { GetForegroundWindow() == self.hwnd };
        let gif_active = self
            .gif
            .as_ref()
            .map(|g| g.playing && fg)
            .unwrap_or(false);
        let inertia = (self.pan_vel_x * self.pan_vel_x + self.pan_vel_y * self.pan_vel_y).sqrt()
            * self.view.zoom
            > 12.0;
        let active = self.frame.is_none()
            || self.load_mark != LoadMark::Idle
            || self.zoom_anim.is_some()
            || (self.zoom_target - self.view.zoom).abs() > 0.0005
            || inertia
            || self.drag.is_some()
            || self.nav_hold.is_some()
            || self.appear < 0.999
            || self.prev.is_some()
            || self.rot_anim.is_some()
            || self.cover_pending.is_some()
            || self.closing.is_some()
            || self.glass_fade_start.is_some()
            || self.glass_prev.is_some()
            || self.glass_refresh_at.is_some()
            || self.wuc_blur_at.is_some()
            || self.details_req_key.is_some()
            || self.details_copied.is_some()
            || self.zoom_hint.is_some()
            || self.print_status.is_some()
            || self.tile_ring.has_pending()
            || self.tile_ring.is_fading()
            || gif_active
            || (self.pano_active && (self.pano_auto || (self.pano_fov_target - self.pano_fov).abs() > 0.0005))
            || (self.film.reveal - if self.film_visible() && (self.settings.nav_bar || self.film.near) { 1.0 } else { 0.0 }).abs() > 0.002
            || (self.film.scroll - self.film.target).abs() > 0.4
            || (self.overlay_alpha - if self.menu_open || self.about_open || self.help_open { 1.0 } else if self.pinned_hidden || match self.settings.overlay_idle.duration() { Some(t) => self.last_input.elapsed() > t, None => false } { 0.0 } else { 1.0 }).abs() > 0.01
            || self.last_input.elapsed() < Duration::from_millis(350);
        let _ = now;
        if active {
            self.ensure_fast_tick();
        } else {
            const IDLE_MS: u32 = 200;
            if self.timer_ms.replace(IDLE_MS) != IDLE_MS {
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_TICK, IDLE_MS, None);
                }
            }
            if self.timer_period.replace(false) {
                unsafe {
                    timeEndPeriod(1);
                }
            }
        }
    }

    fn stop_inertia(&mut self) {
        self.pan_vel_x = 0.0;
        self.pan_vel_y = 0.0;
    }

    fn rotate(&mut self, clockwise: bool) {
        self.tile_load_active = false;
        if self.pano_active {
            return;
        }
        if self.rotate_support != crate::rotate::Support::Supported {
            log::line("rotate ignored: not supported");
            return;
        }
        if self.rot_anim.is_some() {
            return;
        }
        let path = self.path.clone();
        match crate::rotate::rotate(&path, clockwise) {
            Ok(()) => {
                self.last_input = Instant::now();
                // 只失效当前文件的缩略图，不要清空整个文件夹
                self.strip_gen += 1;
                self.thumb_set_gen();
                self.thumbs.remove(&path);
                self.prefetch_invalidate(&path);
                self.details = None;
                self.details_key = None;
                self.details_req_key = None;
                self.details_full = false;
                self.details_view_key = None;
                self.details_mem_forget(&path);
                // 取消在途的 crop/refine；旋转后坐标系已经变了
                self.gen += 1;
                self.crop_pending = false;
                self.crop_failed = false;
                self.crop_key = None;
                self.gif = None;

                let can_rotate_pixels = self
                    .frame
                    .as_ref()
                    .map(|f| !f.is_preview && !f.pixels.is_empty())
                    .unwrap_or(false);
                if can_rotate_pixels && self.rotate_pixels(clockwise) {
                    if self.animations && self.image_anim {
                        self.rot_anim = Some(RotAnim {
                            start: Instant::now(),
                            clockwise,
                        });
                    }
                    self.prev = None;
                    self.transition = 1.0;
                    if self.details_open {
                        self.ensure_details();
                    }
                    self.invalidate();
                } else {
                    // 预览帧或位图上传失败：退回重新解码，但给出明确的“旋转中…”
                    self.crop = None;
                    self.load_mark = LoadMark::Rotating {
                        since: Instant::now(),
                    };
                    let side = self.max_side();
                    self.decoder
                        .request(self.path.clone(), self.gen, side, self.page);
                    self.invalidate();
                }
            }
            Err(message) => {
                self.error = Some(message);
                self.load_mark = LoadMark::Failed;
                self.invalidate();
            }
        }
    }

    /// 把已解码的 base/crop 位图原地旋转 90°，同时映射视角。返回是否成功。
    fn rotate_pixels(&mut self, clockwise: bool) -> bool {
        self.tile_ring.reset(&mut self.renderer);
        let (ow, oh) = self.image_dims;
        let (vw, vh) = self.content();
        let was_fit = (self.view.zoom - View::fit_zoom(ow, oh, vw as f64, vh as f64)).abs() < 1e-3;

        let Some(mut frame) = self.frame.take() else {
            return false;
        };
        let (buf, bw, bh) =
            crate::rotate::rotate_pixels(&frame.pixels, frame.width, frame.height, clockwise);
        let bitmap = match self.renderer.upload(bw, bh, &buf) {
            Ok(b) => b,
            Err(e) => {
                log::line(&format!("rotate upload failed: {e}"));
                self.frame = Some(frame);
                return false;
            }
        };
        frame.bitmap = bitmap;
        frame.width = bw;
        frame.height = bh;
        frame.pixels = std::sync::Arc::new(buf);
        self.frame = Some(frame);
        self.update_image_blur();

        if self.crop.take().is_some() {
            // crop 上传后不再保留 CPU 像素；旋转后交给 tile ring 重新补齐。
            self.crop_key = None;
        }

        let (cx, cy) = if clockwise {
            (oh - self.view.cy, self.view.cx)
        } else {
            (self.view.cy, ow - self.view.cx)
        };
        self.image_dims = (oh, ow);
        if was_fit {
            self.view.reset_fit(oh, ow, vw as f64, vh as f64);
            self.zoom_target = self.view.zoom;
        } else {
            self.view.cx = cx;
            self.view.cy = cy;
        }
        self.zoom_anim = None;
        self.zoom_anchor = (vw as f64 * 0.5, vh as f64 * 0.5);
        log::line(&format!(
            "rotate in-memory cw={} dims {:.0}x{:.0} zoom={:.4}",
            clockwise, self.image_dims.0, self.image_dims.1, self.view.zoom
        ));
        true
    }

    fn draw_background(&mut self, fw: f32, fh: f32) {
        let mode = self.effective_background();
        match mode {
            BackgroundMode::Solid => {
                let (r, g, b) = self.settings.solid_color.rgb();
                let a = self.settings.solid_opacity.clamp(0.0, 1.0);
                if a > 0.001 {
                    self.renderer
                        .fill(rect(0.0, 0.0, fw, fh), Color::rgba(r, g, b, a));
                }
                return;
            }
            BackgroundMode::Glass => {
                self.renderer
                    .fill(rect(0.0, 0.0, fw, fh), Color::rgb(6, 6, 8));
                let vis = 1.0 - self.glass_fade.clamp(0.0, 1.0);
                if vis > 0.001 {
                    if let Some(old) = &self.glass_prev {
                        self.renderer
                            .image(old, rect(0.0, 0.0, fw, fh), vis, true);
                    }
                    if let Some(bd) = &self.glass_bg {
                        let a = if self.glass_prev.is_some() {
                            vis * ease_out_cubic(self.glass_xfade)
                        } else {
                            vis
                        };
                        self.renderer
                            .image(bd, rect(0.0, 0.0, fw, fh), a, true);
                    }
                    let (r, g, b) = self.settings.glass_color.rgb();
                    let a = self.settings.glass_opacity.clamp(0.0, 1.0) * vis;
                    if a > 0.001 {
                        self.renderer
                            .fill(rect(0.0, 0.0, fw, fh), Color::rgba(r, g, b, a));
                    }
                }
                return;
            }
            BackgroundMode::ImageBlur => {
                self.renderer
                    .fill(rect(0.0, 0.0, fw, fh), Color::rgb(6, 6, 8));
                if let Some(bd) = &self.img_blur {
                    let (bw, bh) = self.img_blur_dims;
                    if bw > 0 && bh > 0 {
                        let scale = (fw / bw as f32).max(fh / bh as f32);
                        let w = bw as f32 * scale;
                        let h = bh as f32 * scale;
                        let dst = rect((fw - w) * 0.5, (fh - h) * 0.5, w, h);
                        self.renderer.image(bd, dst, 1.0, true);
                    }
                }
                self.renderer
                    .fill(rect(0.0, 0.0, fw, fh), Color::rgba(0, 0, 0, 0.20));
                return;
            }
            BackgroundMode::Acrylic => {}
        }
        // WUC 自绘实时模糊，以及 Win10/WCA（或退回旧 DWM）系统亚克力：
        // 上层叠染色层和噪点；高对比度/省电模式/关闭透明效果时退回纯色。
        if self.renderer.wuc_active() || self.system_bg {
            let look = self.acrylic_look;
            let (r, g, b) = self.settings.acrylic_color.rgb();
            if look.use_fallback {
                self.renderer
                    .fill(rect(0.0, 0.0, fw, fh), Color::rgb(r, g, b));
                return;
            }
            if !self.renderer.wuc_active() && !self.active {
                // 系统亚克力失焦：DWM 会把实时材质换成灰色 fallback，用不透明深色盖住。
                self.renderer
                    .fill(rect(0.0, 0.0, fw, fh), Color::rgb(6, 6, 8));
                return;
            }
            let a = self.settings.acrylic_opacity.clamp(0.0, 1.0);
            if a > 0.001 {
                self.renderer
                    .fill(rect(0.0, 0.0, fw, fh), Color::rgba(r, g, b, a));
            }
            let noise = self.settings.acrylic_noise.clamp(0.0, 1.0) * 0.12;
            if noise > 0.001 {
                self.renderer.fill_noise(rect(0.0, 0.0, fw, fh), noise);
            }
        }
    }

    fn draw(&mut self) {
        let (cw, ch) = self.client();
        let (vw, vh) = self.content();
        self.ensure_details_cache(cw, ch);
        let (sw, sh) = self.renderer.size();
        // 背景按交换链尺寸铺满，而不是 client：窗口刚显示时 GetClientRect
        // 可能短暂返回错误高度（实测 48px），漏掉的区域会被 DWM 显示成白色。
        let (fw, fh) = (sw as f32, sh as f32);
        let pano_begun = self.pano_active
            && self.pano_ready
            && self.renderer.begin_panorama(
                self.pano_yaw,
                self.pano_pitch,
                self.pano_fov,
                (vw / vh.max(1.0)).max(0.1),
                vw,
            );
        if !pano_begun {
            if let Err(_e) = self.renderer.begin() {
                return;
            }
        }

        if !pano_begun {
            self.draw_background(fw, fh);

            let (ix, iy, iw, ih) =
                self.view
                    .image_rect(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
            // 打开/关闭：0.86 -> 1.0，ease-out（关闭时 ease-in）
            let e = if self.closing.is_some() {
                ease_in_cubic(self.appear)
            } else {
                ease_out_cubic(self.appear)
            };
            let s = (0.86 + 0.14 * e) as f64;
            let cx0 = vw as f64 * 0.5;
            let cy0 = vh as f64 * 0.5;
            let ix2 = cx0 + (ix - cx0) * s;
            let iy2 = cy0 + (iy - cy0) * s;
            let iw2 = iw * s;
            let ih2 = ih * s;
            let dst = rect(ix2 as f32, iy2 as f32, iw2 as f32, ih2 as f32);

            // 动画期间用线性采样，稳定后用高质量
            let rot_angle = self.rot_anim.map(|a| {
                let p = ease_out_cubic(a.start.elapsed().as_secs_f32() / 0.20);
                let from = if a.clockwise { -90.0 } else { 90.0 };
                from * (1.0 - p)
            });
            let moving = self.appear < 0.999
                || self.prev.is_some()
                || rot_angle.is_some()
                || (self.zoom_target - self.view.zoom).abs() > 0.002;
            if let Some(angle) = rot_angle {
                self.renderer
                    .push_rotation(angle, (ix2 + iw2 * 0.5) as f32, (iy2 + ih2 * 0.5) as f32);
            }

            if let Some(prev) = &self.prev {
                let t = ease_out_cubic(self.transition);
                // 旧图保持不透明，新图从 0 淡入覆盖。
                // 如果两张都半透明，背景会按 t(1-t) 透出来，看起来像闪一下。
                let a = e;
                let p_dst = if self.prev_refine {
                    // 精修：同一矩形，交叉淡入
                    dst
                } else {
                    // 翻页：旧图按自身比例居中，并沿翻页方向偏移
                    let pw = prev.width as f64 * self.view.zoom;
                    let ph = prev.height as f64 * self.view.zoom;
                    let dx = self.prev_dir * 14.0 * (1.0 - t) * self.dpi;
                    rect(
                        (vw as f64 * 0.5 - pw * 0.5) as f32 + dx,
                        (vh as f64 * 0.5 - ph * 0.5) as f32,
                        pw as f32,
                        ph as f32,
                    )
                };
                if self.inverted {
                    self.renderer.image_inverted(&prev.bitmap, p_dst, a, false, !moving);
                } else {
                    self.renderer.image(&prev.bitmap, p_dst, a, !moving);
                }
            }
            if let Some(loaded) = &self.frame {
                let a = if self.prev.is_some() {
                    self.transition
                } else {
                    1.0
                } * e;
                let hq = !moving && !loaded.is_preview;
                if loaded.has_alpha {
                    draw_alpha_bg(&mut self.renderer, self.settings.alpha_bg, dst, a);
                }
                let bmp = match &self.gif {
                    Some(g) => g
                        .frames
                        .get(g.index)
                        .and_then(|f| f.as_ref())
                        .unwrap_or(&loaded.bitmap),
                    None => &loaded.bitmap,
                };
                let pixelated = self.pixelated();
                if self.inverted {
                    self.renderer.image_inverted(bmp, dst, a, pixelated, hq);
                } else if pixelated {
                    self.renderer.image_pixelated(bmp, dst, a);
                } else {
                    self.renderer.image(bmp, dst, a, hq);
                }
            }
            let tile_strength = self.tile_layer_strength();
            if tile_strength > 0.001 {
                let img_w = self.image_dims.0.max(1.0);
                let img_h = self.image_dims.1.max(1.0);
                let a = if self.prev.is_some() {
                    self.transition
                } else {
                    1.0
                } * e
                    * tile_strength;
                let pixelated = self.pixelated();
                self.tile_ring.draw(
                    &mut self.renderer,
                    ix2 as f32,
                    iy2 as f32,
                    iw2 as f32,
                    ih2 as f32,
                    img_w as f32,
                    img_h as f32,
                    a,
                    self.inverted,
                    pixelated,
                    self.animations,
                );
            }
            if let Some(c) = &self.crop {
                let img_w = self.image_dims.0.max(1.0);
                let img_h = self.image_dims.1.max(1.0);
                let cdst = rect(
                    (ix2 + c.x / img_w * iw2) as f32,
                    (iy2 + c.y / img_h * ih2) as f32,
                    (c.w / img_w * iw2) as f32,
                    (c.h / img_h * ih2) as f32,
                );
                let a = if self.prev.is_some() {
                    self.transition
                } else {
                    1.0
                } * e;
                let hq = !moving;
                let pixelated = self.pixelated();
                if self.inverted {
                    self.renderer.image_inverted(&c.bitmap, cdst, a, pixelated, hq);
                } else if pixelated {
                    self.renderer.image_pixelated(&c.bitmap, cdst, a);
                } else {
                    self.renderer.image(&c.bitmap, cdst, a, hq);
                }
            }
            if rot_angle.is_some() {
                self.renderer.reset_transform();
            }
        }

        self.draw_loupe(vw, vh);
        if self.details_visible() {
            let pw = self.details_width_for(cw);
            let px = cw - pw;
            if let Some(bmp) = self.details_cache.clone() {
                self.renderer
                    .image(&bmp, rect(px, 0.0, pw, ch), 1.0, false);
            } else {
                self.draw_details(cw, ch);
            }
        }

        let layout = self.layout();
        let cap = (
            layout.capsule.left,
            layout.capsule.top,
            layout.capsule.right,
            layout.capsule.bottom,
        );
        if cap != self.last_capsule {
            self.last_capsule = cap;
            log::line(&format!(
                "capsule l={:.1} t={:.1} r={:.1} b={:.1}  client={:.0}x{:.0} dpi={:.2} mode={}",
                cap.0,
                cap.1,
                cap.2,
                cap.3,
                cw,
                ch,
                self.dpi,
                if self.mode == Mode::Window {
                    "win"
                } else {
                    "fs"
                }
            ));
        }
        let a = self.overlay_alpha;
        if a > 0.01 {
            // 顶部渐变遮罩：窗口模式下照片铺满，文字需要底衬
            if self.mode == Mode::Window {
                self.renderer.fill_vgradient(
                    rect(0.0, 0.0, cw, 64.0 * self.dpi),
                    Color::rgba(0, 0, 0, 0.40 * a),
                    Color::rgba(0, 0, 0, 0.0),
                );
            }

            let mut name = self
                .ui_path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if self.pages > 1 {
                name.push_str(&format!("   {}/{}", self.page + 1, self.pages));
            }
            self.renderer
                .text(
                    &name,
                    rect(
                        24.0 * self.dpi,
                        11.0 * self.dpi,
                        (layout.capsule.left - 36.0 * self.dpi).max(80.0),
                        layout.title_h,
                    ),
                    13.0,
                    Color::rgba(255, 255, 255, 0.65 * a),
                    Align::Left,
                )
                .ok();

            // 一整条胶囊
            self.renderer.fill_round(
                layout.capsule,
                13.0 * self.dpi,
                Color::rgba(16, 16, 18, 0.55 * a),
            );
            self.renderer.stroke_round(
                layout.capsule,
                13.0 * self.dpi,
                Color::rgba(255, 255, 255, 0.14 * a),
                1.0,
            );

            let ids = self.capsule_buttons();
            for (i, id) in ids.iter().enumerate() {
                let glyph = match *id {
                    0 => {
                        if self.mode == Mode::Fullscreen {
                            '\u{E73F}'
                        } else {
                            '\u{E740}'
                        }
                    }
                    1 => '\u{E7A7}',
                    2 => '\u{E7A6}',
                    3 => '\u{E946}',
                    4 => '\0',
                    5 => '\u{E711}',
                    6 => '\u{E749}',
                    7 => '\u{E840}',
                    _ => '\0',
                };
                let pin_active = *id == 7 && self.effective_topmost();
                let slot =
                    layout.capsule.left + CAPSULE_PAD * self.dpi + (i as f32) * 26.0 * self.dpi;
                if self.pressed_button == Some(*id)
                    || self.hover_button == Some(*id)
                    || pin_active
                {
                    self.renderer.fill_round(
                        rect(
                            slot + 2.0 * self.dpi,
                            layout.capsule.top + 3.0 * self.dpi,
                            22.0 * self.dpi,
                            20.0 * self.dpi,
                        ),
                        8.0 * self.dpi,
                        Color::rgba(
                            255,
                            255,
                            255,
                            if pin_active
                                && self.pressed_button != Some(*id)
                                && self.hover_button != Some(*id)
                            {
                                0.16 * a
                            } else {
                                0.20 * a
                            },
                        ),
                    );
                }
                if *id == 4 {
                    // 三个竖点
                    let cx = slot + 13.0 * self.dpi;
                    let cy = layout.capsule.top + 13.0 * self.dpi;
                    let r = 1.5 * self.dpi;
                    for k in -1..=1 {
                        let yy = cy + k as f32 * 5.0 * self.dpi;
                        self.renderer.fill_round(
                            rect(cx - r, yy - r, r * 2.0, r * 2.0),
                            r,
                            Color::rgba(255, 255, 255, 0.85 * a),
                        );
                    }
                } else {
                    self.renderer
                        .icon(
                            glyph,
                            rect(
                                slot,
                                layout.capsule.top + 3.0 * self.dpi,
                                26.0 * self.dpi,
                                22.0 * self.dpi,
                            ),
                            Color::rgba(
                                255,
                                255,
                                255,
                                if pin_active { 1.0 * a } else { 0.85 * a },
                            ),
                        )
                        .ok();
                }
            }

            if self.folder.len() > 1 {
                let r = layout.arrow_r;
                for (cx, glyph, enabled) in [
                    (layout.left_arrow.0, "‹", self.index > 0),
                    (
                        layout.right_arrow.0,
                        "›",
                        self.index + 1 < self.folder.len(),
                    ),
                ] {
                    if !enabled {
                        continue;
                    }
                    self.renderer.fill_round(
                        rect(cx - r, layout.left_arrow.1 - r, r * 2.0, r * 2.0),
                        r,
                        Color::rgba(255, 255, 255, 0.08 * a),
                    );
                    self.renderer
                        .text(
                            glyph,
                            rect(cx - r, layout.left_arrow.1 - r * 1.1, r * 2.0, r * 2.0),
                            22.0,
                            Color::rgba(255, 255, 255, 0.75 * a),
                            Align::Center,
                        )
                        .ok();
                }
            }
        }

        let badge = if self.pano_active {
            Some("360°".to_string())
        } else if crate::raw::is_raw(&self.ui_path) {
            Some(crate::i18n::t("RAW 预览", "RAW preview").to_string())
        } else {
            None
        };
        if let Some(text) = badge {
            let ba = self.overlay_alpha;
            if ba > 0.01 {
                let d = self.dpi;
                let w = self.renderer.measure(&text, 10.5 * d) + 18.0 * d;
                let h = 22.0 * d;
                // 详情面板打开时，把徽标放到面板左上角的空白“额头”里；
                // 否则保持在胶囊下方。
                let (bx, by) = if self.details_visible() {
                    let pw = self.details_width_for(cw);
                    (cw - pw + 18.0 * d, 12.0 * d)
                } else {
                    (layout.capsule.right - w, layout.capsule.bottom + 6.0 * d)
                };
                let pill = rect(bx, by, w, h);
                self.renderer
                    .fill_round(pill, 11.0 * d, Color::rgba(16, 16, 18, 0.62 * ba));
                self.renderer.stroke_round(
                    pill,
                    11.0 * d,
                    Color::rgba(255, 255, 255, 0.16 * ba),
                    1.0,
                );
                self.renderer
                    .text(
                        &text,
                        rect(pill.left, pill.top, w, h),
                        10.5 * d,
                        Color::rgba(255, 255, 255, 0.90 * ba),
                        Align::Center,
                    )
                    .ok();
            }
        }
        self.draw_load_mark();
        self.draw_status_pills(vw, vh);
        self.draw_filmstrip(vw, vh);

        if let Some((z, at)) = self.zoom_hint {
            let t = at.elapsed().as_secs_f32();
            if t < 1.0 {
                let a = if t < 0.8 { 1.0 } else { 1.0 - (t - 0.8) / 0.2 };
                let d = self.dpi;
                let w = 64.0 * d;
                let h = 26.0 * d;
                let film_lift = if self.film_visible() && self.film.reveal > 0.2 {
                    150.0 * d
                } else {
                    58.0 * d
                };
                let pill = rect((vw - w) * 0.5, vh - film_lift - h, w, h);
                self.renderer
                    .fill_round(pill, 8.0 * d, Color::rgba(20, 20, 22, 0.78 * a));
                self.renderer.stroke_round(
                    pill,
                    8.0 * d,
                    Color::rgba(255, 255, 255, 0.14 * a),
                    1.0,
                );
                self.renderer
                    .text(
                        &format!("{:.0}%", z * 100.0),
                        rect(pill.left, pill.top, w, h),
                        12.0 * d,
                        Color::rgba(255, 255, 255, 0.92 * a),
                        Align::Center,
                    )
                    .ok();
            }
        }

        if self.mode == Mode::Window {
            self.renderer.stroke_round(
                rect(0.5, 0.5, cw - 1.0, ch - 1.0),
                0.0,
                Color::rgba(255, 255, 255, 0.10 * a.max(0.25)),
                1.0,
            );
        }

        self.codec_buttons.clear();
        if let Some(err) = &self.error {
            if let Some(prompt) = self.codec_prompt {
                let card_w = 560.0_f32.min(cw - 80.0);
                let card_h = 164.0;
                let card = rect((cw - card_w) * 0.5, (ch - card_h) * 0.5, card_w, card_h);
                self.renderer
                    .fill_round(card, 12.0, Color::rgba(28, 28, 32, 0.94));
                self.renderer
                    .stroke_round(card, 12.0, Color::rgba(255, 255, 255, 0.10), 1.0);
                self.renderer
                    .text(
                        crate::i18n::t(prompt.title.0, prompt.title.1),
                        rect(card.left, card.top + 18.0, card_w, 22.0),
                        14.0,
                        Color::rgba(255, 255, 255, 0.92),
                        Align::Center,
                    )
                    .ok();
                self.renderer
                    .text(
                        crate::i18n::t(prompt.hint.0, prompt.hint.1),
                        rect(card.left, card.top + 44.0, card_w, 18.0),
                        11.5,
                        Color::rgba(255, 255, 255, 0.52),
                        Align::Center,
                    )
                    .ok();
                let btn_w = 220.0_f32;
                let gap = 12.0;
                let total = prompt.buttons.len() as f32 * btn_w
                    + (prompt.buttons.len() as f32 - 1.0).max(0.0) * gap;
                let mut bx = card.left + (card_w - total) * 0.5;
                for &((label_zh, label_en), id) in prompt.buttons {
                    let btn = rect(bx, card.top + 70.0, btn_w, 32.0);
                    self.renderer
                        .fill_round(btn, 8.0, Color::rgba(255, 255, 255, 0.92));
                    self.renderer
                        .text(
                            crate::i18n::t(label_zh, label_en),
                            rect(
                                btn.left,
                                btn.top,
                                btn.right - btn.left,
                                btn.bottom - btn.top,
                            ),
                            12.0,
                            Color::rgba(20, 20, 23, 0.92),
                            Align::Center,
                        )
                        .ok();
                    self.codec_buttons.push((btn, id));
                    bx += btn_w + gap;
                }
                self.renderer
                    .text(
                        crate::i18n::t(prompt.note.0, prompt.note.1),
                        rect(card.left, card.top + 108.0, card_w, 16.0),
                        9.5,
                        Color::rgba(255, 255, 255, 0.40),
                        Align::Center,
                    )
                    .ok();
                self.renderer
                    .text(
                        crate::i18n::t("按 Esc 或 F1 关闭", "Press Esc or F1 to close"),
                        rect(card.left, card.top + 134.0, card_w, 18.0),
                        11.0,
                        Color::rgba(255, 255, 255, 0.42),
                        Align::Center,
                    )
                    .ok();
                let _ = err;
            } else {
                let card_w = 420.0_f32.min(cw - 80.0);
                let card_h = 92.0;
                let card = rect((cw - card_w) * 0.5, (ch - card_h) * 0.5, card_w, card_h);
                self.renderer
                    .fill_round(card, 12.0, Color::rgba(28, 28, 32, 0.92));
                self.renderer
                    .stroke_round(card, 12.0, Color::rgba(255, 255, 255, 0.10), 1.0);
                self.renderer
                    .text(
                        err,
                        rect(card.left, card.top + 24.0, card_w, 20.0),
                        13.0,
                        Color::rgba(255, 255, 255, 0.88),
                        Align::Center,
                    )
                    .ok();
                self.renderer
                    .text(
                        crate::i18n::t("按 Esc 或 F1 关闭", "Press Esc or F1 to close"),
                        rect(card.left, card.top + 54.0, card_w, 18.0),
                        12.0,
                        Color::rgba(255, 255, 255, 0.45),
                        Align::Center,
                    )
                    .ok();
            }
        }

        self.draw_menu(cw, ch);
        self.draw_about(cw, ch);
        self.draw_help(cw, ch);

        if !self.shot_done {
            if let Some(path) = &self.shot_path {
                if self.frame.is_some() && self.appear > 0.99 {
                    self.renderer.snapshot = Some(path.clone());
                    self.shot_done = true;
                }
            }
        }
        let _ = self.renderer.end();
        if self.nav_present_pending {
            self.nav_present_pending = false;
            self.note_nav_frame();
        }
    }

    fn draw_menu(&mut self, _cw: f32, ch: f32) {
        if !self.menu_open {
            self.menu_rects.clear();
            return;
        }
        let d = self.dpi;
        let a = self.overlay_alpha.max(0.55);
        let layout = self.layout();
        let w = 220.0 * d;
        let rows_h = 42.0 * d;
        let show_pano = self.pano_available || self.pano_active;
        let rows_n = if show_pano { 5.0 } else { 4.0 };
        let h = rows_h * rows_n + 12.0 * d;
        let x = (layout.capsule.right - w).max(8.0 * d);
        let y = (layout.capsule.bottom + 8.0 * d).min(ch - h - 8.0 * d);
        let panel = rect(x, y, w, h);
        self.menu_panel = panel;
        self.renderer
            .fill_round(panel, 10.0 * d, Color::rgba(22, 22, 26, 0.98 * a));
        self.renderer
            .stroke_round(panel, 10.0 * d, Color::rgba(255, 255, 255, 0.13 * a), 1.0);

        self.menu_rects.clear();
        let mut rows: Vec<(&str, u8)> = vec![
            (crate::i18n::t("设置", "Settings"), 0),
            (crate::i18n::t("语言", "Language"), 255),
            (crate::i18n::t("快捷键帮助", "Keyboard shortcuts"), 8),
            (crate::i18n::t("关于", "About"), 3),
        ];
        if show_pano {
            rows.insert(
                1,
                (
                    if self.pano_active {
                        crate::i18n::t("退出全景", "Exit panorama")
                    } else {
                        crate::i18n::t("全景模式", "Panorama")
                    },
                    7,
                ),
            );
        }
        for (i, (label, id)) in rows.iter().enumerate() {
            let row = rect(
                panel.left + 6.0 * d,
                panel.top + 6.0 * d + i as f32 * rows_h,
                w - 12.0 * d,
                rows_h,
            );
            let hovered = if *id == 255 {
                matches!(self.menu_hover, Some(1) | Some(2))
            } else {
                self.menu_hover == Some(*id)
            };
            if hovered {
                self.renderer
                    .fill_round(row, 7.0 * d, Color::rgba(255, 255, 255, 0.08 * a));
            }
            self.renderer
                .text(
                    label,
                    rect(
                        row.left + 12.0 * d,
                        row.top + (rows_h - 20.0 * d) * 0.5,
                        row.right - row.left - 12.0 * d,
                        20.0 * d,
                    ),
                    12.5 * d,
                    Color::rgba(255, 255, 255, 0.86 * a),
                    Align::Left,
                )
                .ok();
            if *id == 255 {
                let sw = 46.0 * d;
                let sh = 24.0 * d;
                let gap = 4.0 * d;
                let sx = row.right - sw * 2.0 - gap - 10.0 * d;
                let sy = row.top + (row.bottom - row.top - sh) * 0.5;
                for (k, (text, chip_id)) in [("中文", 1u8), ("EN", 2u8)].iter().enumerate() {
                    let sr = rect(sx + k as f32 * (sw + gap), sy, sw, sh);
                    let on = (self.settings.lang == crate::i18n::Lang::Zh) == (*chip_id == 1);
                    if on {
                        self.renderer
                            .fill_round(sr, 6.0 * d, Color::rgba(255, 255, 255, 0.90 * a));
                    } else if self.menu_hover == Some(*chip_id) {
                        self.renderer
                            .fill_round(sr, 6.0 * d, Color::rgba(255, 255, 255, 0.08 * a));
                    }
                    self.renderer
                        .text(
                            text,
                            rect(sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top),
                            11.0 * d,
                            Color::rgba(20, 20, 23, if on { 0.92 * a } else { 0.0 }),
                            Align::Center,
                        )
                        .ok();
                    if !on {
                        self.renderer
                            .text(
                                text,
                                rect(sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top),
                                11.0 * d,
                                Color::rgba(255, 255, 255, 0.60 * a),
                                Align::Center,
                            )
                            .ok();
                    }
                    self.menu_rects.push((sr, *chip_id));
                }
                continue;
            }
            self.menu_rects.push((row, *id));
        }
    }

    fn draw_about(&mut self, cw: f32, ch: f32) {
        if !self.about_open {
            return;
        }
        let d = self.dpi;
        let a = self.overlay_alpha.max(0.6);
        self.renderer
            .fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.55 * a));
        let w = 480.0 * d;
        let h = 280.0 * d;
        let x = (cw - w) * 0.5;
        let y = (ch - h) * 0.5;
        let panel = rect(x, y, w, h);
        self.about_panel = panel;
        self.renderer
            .fill_round(panel, 14.0 * d, Color::rgba(20, 20, 23, 0.98 * a));
        self.renderer
            .stroke_round(panel, 14.0 * d, Color::rgba(255, 255, 255, 0.12 * a), 1.0);

        let pad = 28.0 * d;
        self.renderer
            .text(
                "Micasa image viewer",
                rect(x + pad, y + 28.0 * d, w - pad * 2.0, 30.0 * d),
                19.0 * d,
                Color::rgba(255, 255, 255, 0.94 * a),
                Align::Left,
            )
            .ok();
        self.renderer
            .text(
                crate::i18n::t(
                    "轻量 Windows 看图工具",
                    "A lightweight Windows image viewer",
                ),
                rect(x + pad, y + 62.0 * d, w - pad * 2.0, 20.0 * d),
                12.0 * d,
                Color::rgba(255, 255, 255, 0.55 * a),
                Align::Left,
            )
            .ok();
        self.renderer
            .text(
                &format!(
                    "{} {}   ·   MIT License",
                    crate::i18n::t("版本", "Version"),
                    env!("CARGO_PKG_VERSION")
                ),
                rect(x + pad, y + 96.0 * d, w - pad * 2.0, 18.0 * d),
                11.0 * d,
                Color::rgba(255, 255, 255, 0.42 * a),
                Align::Left,
            )
            .ok();
        self.renderer
            .text(
                "https://github.com/Llesue/micasa",
                rect(x + pad, y + 120.0 * d, w - pad * 2.0, 18.0 * d),
                10.5 * d,
                Color::rgba(255, 255, 255, 0.36 * a),
                Align::Left,
            )
            .ok();

        let btn_y = y + h - 60.0 * d;
        let link = rect(x + pad, btn_y, 160.0 * d, 32.0 * d);
        self.renderer
            .fill_round(link, 8.0 * d, Color::rgba(255, 255, 255, 0.10 * a));
        self.renderer
            .text(
                crate::i18n::t("打开项目主页", "Open project page"),
                rect(
                    link.left,
                    link.top,
                    link.right - link.left,
                    link.bottom - link.top,
                ),
                11.0 * d,
                Color::rgba(255, 255, 255, 0.80 * a),
                Align::Center,
            )
            .ok();
        self.about_link = Some(link);

        let close = rect(x + w - pad - 76.0 * d, btn_y, 76.0 * d, 32.0 * d);
        self.renderer
            .fill_round(close, 8.0 * d, Color::rgba(255, 255, 255, 0.92 * a));
        self.renderer
            .text(
                crate::i18n::t("关闭", "Close"),
                rect(
                    close.left,
                    close.top,
                    close.right - close.left,
                    close.bottom - close.top,
                ),
                11.5 * d,
                Color::rgba(20, 20, 23, 0.92 * a),
                Align::Center,
            )
            .ok();
        self.about_close = Some(close);
        self.renderer
            .text(
                crate::i18n::t(
                    crate::i18n::t("按 Esc 或 F1 关闭", "Press Esc or F1 to close"),
                    "Press Esc to close",
                ),
                rect(x + pad, y + h - 24.0 * d, w - pad * 2.0, 16.0 * d),
                10.0 * d,
                Color::rgba(255, 255, 255, 0.32 * a),
                Align::Left,
            )
            .ok();
    }

    fn print_current(&mut self) {
        if self.frame.is_none() || self.closing.is_some() {
            return;
        }
        match crate::print::request(self.hwnd, self.path.clone(), self.page) {
            Ok(true) => {
                self.print_status = Some((
                    crate::i18n::t("正在打印…", "Printing…").to_string(),
                    Instant::now(),
                ));
                self.last_input = Instant::now();
            }
            Ok(false) => {}
            Err(e) => {
                self.print_status = Some((e, Instant::now()));
            }
        }
        self.invalidate();
    }

    fn draw_help(&mut self, cw: f32, ch: f32) {
        if !self.help_open {
            return;
        }
        let d = self.dpi;
        let a = 1.0;
        self.renderer
            .fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.55 * a));
        let w = (760.0 * d).min(cw - 40.0 * d);
        let h = (330.0 * d).min(ch - 40.0 * d);
        let x = (cw - w) * 0.5;
        let y = (ch - h) * 0.5;
        let panel = rect(x, y, w, h);
        self.help_panel = panel;
        self.renderer
            .fill_round(panel, 14.0 * d, Color::rgba(20, 20, 23, 0.98 * a));
        self.renderer
            .stroke_round(panel, 14.0 * d, Color::rgba(255, 255, 255, 0.12 * a), 1.0);

        let pad = 32.0 * d;
        self.renderer
            .text(
                crate::i18n::t("快捷键", "Keyboard shortcuts"),
                rect(x + pad, y + 24.0 * d, w - pad * 2.0, 28.0 * d),
                20.0 * d,
                Color::rgba(255, 255, 255, 0.98 * a),
                Align::Left,
            )
            .ok();
        self.renderer
            .text(
                crate::i18n::t("按 Esc 或 F1 关闭", "Press Esc or F1 to close"),
                rect(x + pad, y + h - 34.0 * d, w - pad * 2.0, 18.0 * d),
                10.5 * d,
                Color::rgba(255, 255, 255, 0.48 * a),
                Align::Left,
            )
            .ok();

        let close = rect(x + w - pad - 30.0 * d, y + 16.0 * d, 30.0 * d, 30.0 * d);
        let cc = Color::rgba(255, 255, 255, 0.55 * a);
        let cx = close.left + 15.0 * d;
        let cy = close.top + 15.0 * d;
        let e = 5.0 * d;
        self.renderer.line(cx - e, cy - e, cx + e, cy + e, cc, 1.4 * d);
        self.renderer.line(cx + e, cy - e, cx - e, cy + e, cc, 1.4 * d);
        self.help_close = Some(close);

        let rows: [(&str, &str, &str, &str); 14] = [
            ("← / →", "上一张 / 下一张", "Prev / next", "按住约 2 秒加速"),
            ("↑ / ↓", "放大 / 缩小", "Zoom in/out", "每次 1.1×"),
            ("0 / 1", "适应窗口 / 100%", "Fit / 100%", ""),
            ("滚轮", "缩放 / 翻页", "Zoom / page", "看设置"),
            ("双击图片", "fit ↔ 100%", "fit ↔ 100%", ""),
            ("按住 ← / →", "加速切换", "Fast nav", "2 秒最快"),
            ("R / Shift+R", "旋转 90°", "Rotate 90°", "写 EXIF"),
            ("I", "详情面板", "Details", ""),
            ("Shift", "圆形放大镜", "Magnifier", "按住出准星，点击钉住 100%"),
            ("P", "360° 全景", "360° panorama", "2:1 图"),
            ("Ctrl+P", "打印", "Print", "当前页"),
            ("F11", "窗口 / 全屏", "Window / full", ""),
            ("Esc", "关闭面板 / 退出", "Close / exit", ""),
            ("Ctrl+I", "反色显示", "Invert", "隐藏功能"),
        ];
        let gap = 16.0 * d;
        let col_w = (w - pad * 2.0 - gap * 2.0) / 3.0;
        let row_h = 38.0 * d;
        let key_w = 104.0 * d;
        let start_y = y + 80.0 * d;
        for (i, (key, zh, en, note)) in rows.iter().enumerate() {
            let col = i / 5;
            let row = i % 5;
            let rx = x + pad + col as f32 * (col_w + gap);
            let ry = start_y + row as f32 * row_h;
            self.renderer
                .text(
                    key,
                    rect(rx, ry, key_w, 22.0 * d),
                    13.5 * d,
                    Color::rgba(255, 255, 255, 1.0 * a),
                    Align::Left,
                )
                .ok();
            let desc = crate::i18n::t(zh, en);
            self.renderer
                .text(
                    desc,
                    rect(rx + key_w, ry, col_w - key_w, 22.0 * d),
                    13.0 * d,
                    Color::rgba(255, 255, 255, 0.84 * a),
                    Align::Left,
                )
                .ok();
            if !note.is_empty() {
                self.renderer
                    .text(
                        note,
                        rect(rx, ry + 19.0 * d, col_w, 16.0 * d),
                        10.0 * d,
                        Color::rgba(255, 255, 255, 0.55 * a),
                        Align::Left,
                    )
                    .ok();
            }
        }
    }

    fn menu_click(&mut self, x: f32, y: f32) {
        let hit = self
            .menu_rects
            .iter()
            .find(|(r, _)| rect_contains(*r, x, y))
            .map(|(_, id)| *id);
        match hit {
            Some(0) => {
                self.menu_open = false;
                self.open_settings_window();
            }
            Some(1) => self.set_lang(crate::i18n::Lang::Zh),
            Some(2) => self.set_lang(crate::i18n::Lang::En),
            Some(3) => {
                self.menu_open = false;
                self.about_open = true;
            }
            Some(7) => {
                self.menu_open = false;
                self.toggle_panorama();
            }
            Some(8) => {
                self.menu_open = false;
                self.help_open = true;
                self.last_input = Instant::now();
            }
            _ => {
                if !rect_contains(self.menu_panel, x, y) {
                    self.menu_open = false;
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn about_click(&mut self, x: f32, y: f32) {
        if let Some(r) = self.about_link {
            if rect_contains(r, x, y) {
                let _ = shell_open("https://github.com/Llesue/micasa");
                return;
            }
        }
        if let Some(r) = self.about_close {
            if rect_contains(r, x, y) {
                self.about_open = false;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                return;
            }
        }
        if !rect_contains(self.about_panel, x, y) {
            self.about_open = false;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    fn set_lang(&mut self, lang: crate::i18n::Lang) {
        self.settings.lang = lang;
        crate::i18n::set(lang);
        self.renderer.clear_text_cache();
        if let Some(r) = self.settings_renderer.as_mut() {
            r.clear_text_cache();
        }
        self.settings.save();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn apply_settings_live(&mut self) {
        self.settings_changed_live = true;
        self.settings_live_since = Instant::now();
        self.apply_settings_changes(false);
    }

    fn apply_settings_commit(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::None => return,
            SettingsAction::Close => {
                self.hide_settings_window();
                return;
            }
            SettingsAction::OpenStore(id) => {
                self.open_store(id);
                return;
            }
            SettingsAction::Changed | SettingsAction::Reset => {}
        }
        self.apply_settings_changes(true);
    }

    fn apply_settings_changes(&mut self, commit: bool) {
        if commit {
            self.settings_changed_live = false;
            self.settings.save();
        }
        let formats_changed = self.applied_formats != self.settings.formats_mask();
        let mode_changed = self.applied_background != self.settings.background;
        let acrylic_blur_changed =
            (self.settings.acrylic_blur - self.applied_acrylic_blur).abs() > 0.0005;
        let glass_blur_changed =
            (self.settings.glass_blur - self.applied_glass_blur).abs() > 0.0005;
        let image_blur_changed =
            (self.settings.image_blur - self.applied_image_blur).abs() > 0.0005;
        let top_changed = self.settings.always_on_top != self.last_always_on_top;
        let nav_changed = self.applied_nav_bar != self.settings.nav_bar;
        let cache_policy = self.settings.cache_policy();
        self.decoder.set_cache_policy(cache_policy);
        self.tile_ring.set_cache_policy(cache_policy);
        if let Some(d) = self.loupe_decoder.as_ref() {
            d.set_cache_policy(cache_policy);
        }
        if top_changed {
            self.last_always_on_top = self.settings.always_on_top;
            self.topmost_override = None;
        }
        if mode_changed {
            let wuc_active = self.renderer.wuc_active();
            self.system_bg = crate::window::set_backdrop(
                self.hwnd,
                self.settings.background,
                wuc_active,
            );
            self.sync_wuc_backdrop();
        }
        if top_changed {
            self.apply_topmost();
        }
        if acrylic_blur_changed && self.renderer.wuc_active() {
            let std_dev = (self.settings.acrylic_blur.clamp(0.0, 1.0) * 48.0).max(0.01);
            if commit {
                self.wuc_blur_pending = None;
                self.wuc_blur_at = None;
                self.renderer.set_wuc_blur(std_dev);
            } else {
                // 连续拖动滑块时合并 40ms 再重建 WUC 模糊效果。
                self.wuc_blur_pending = Some(std_dev);
                self.wuc_blur_at = Some(Instant::now() + Duration::from_millis(40));
            }
        }
        if self.effective_background() == BackgroundMode::ImageBlur
            && (mode_changed || image_blur_changed || self.img_blur.is_none())
        {
            self.update_image_blur();
        }
        if self.background_is_glass() {
            if mode_changed || self.glass_bg.is_none() {
                self.request_glass_refresh();
                self.glass_fade = 0.0;
                self.glass_fade_start = None;
                self.glass_drop_pending = false;
                self.glass_refresh_at = None;
            } else if glass_blur_changed && self.glass_refresh_at.is_none() {
                self.glass_refresh_at = Some(Instant::now() + Duration::from_millis(35));
            }
        } else if mode_changed {
            self.glass_dragging = false;
            self.glass_drop_pending = false;
            self.glass_refresh_at = None;
            self.glass_fade_start = None;
            self.glass_refresh_after_cover = false;
        }
        self.applied_background = self.settings.background;
        self.applied_glass_blur = self.settings.glass_blur;
        self.applied_image_blur = self.settings.image_blur;
        self.applied_formats = self.settings.formats_mask();
        self.applied_acrylic_blur = self.settings.acrylic_blur;
        self.image_anim = self.settings.image_anim.enabled(self.animations);
        if nav_changed {
            self.applied_nav_bar = self.settings.nav_bar;
            if self.settings.nav_bar {
                self.film.center_pending = true;
            } else {
                self.film.near = false;
            }
        }
        if self.settings.details_default != self.last_details_default {
            self.last_details_default = self.settings.details_default;
            self.set_details(self.settings.details_default);
        }
        if formats_changed {
            self.request_scan();
        }
        self.last_input = Instant::now();
        if !self.settings_changed_live || commit {
            log::line("settings changed");
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        self.invalidate_settings();
    }

    fn begin_load(&mut self) {
        if matches!(
            self.load_mark,
            LoadMark::Idle | LoadMark::Done { .. } | LoadMark::Failed
        ) {
            self.load_mark = LoadMark::Pending {
                since: Instant::now(),
            };
        }
    }

    /// 主图到位。转圈已经在转的话，至少让它转满 300ms 再切对勾，避免抽一下。
    fn settle_load(&mut self, now: Instant) {
        self.load_mark = match self.load_mark {
            LoadMark::Pending { .. } => LoadMark::Idle,
            LoadMark::Spinning {
                since,
                settle: None,
            } => {
                let at = (since + LOAD_SPIN_MIN).max(now);
                LoadMark::Spinning {
                    since,
                    settle: Some(at),
                }
            }
            LoadMark::Rotating { since } => LoadMark::Done {
                since: now,
                spin: since,
            },
            other => other,
        };
    }

    fn details_cache_key_for(&self, cw: f32, ch: f32) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        cw.to_bits().hash(&mut h);
        ch.to_bits().hash(&mut h);
        self.dpi.to_bits().hash(&mut h);
        self.details_scroll.to_bits().hash(&mut h);
        self.details_show_gps.hash(&mut h);
        self.details_copied.is_some().hash(&mut h);
        crate::i18n::is_en().hash(&mut h);
        self.ui_path.hash(&mut h);
        self.ui_dims.0.to_bits().hash(&mut h);
        self.ui_dims.1.to_bits().hash(&mut h);
        self.ui_has_frame.hash(&mut h);
        self.hist_bmp.is_some().hash(&mut h);
        if let Some(details) = &self.details {
            details.sections.len().hash(&mut h);
            for sec in &details.sections {
                sec.title.hash(&mut h);
                for (k, v) in &sec.rows {
                    k.hash(&mut h);
                    v.hash(&mut h);
                }
            }
            details.gps.len().hash(&mut h);
            if self.details_show_gps {
                for (k, v) in &details.gps {
                    k.hash(&mut h);
                    v.hash(&mut h);
                }
            }
        } else {
            0u8.hash(&mut h);
        }
        h.finish()
    }

    fn ensure_details_cache(&mut self, cw: f32, ch: f32) {
        if !self.details_visible() {
            self.details_cache = None;
            return;
        }
        let key = self.details_cache_key_for(cw, ch);
        if self.details_cache.is_some() && self.details_cache_key == key {
            return;
        }
        let pw = self.details_width_for(cw);
        if pw < 80.0 {
            return;
        }
        let px = cw - pw;
        let w = pw.ceil().max(1.0) as u32;
        let h = ch.ceil().max(1.0) as u32;
        if !self.renderer.begin_offscreen(w, h, -px) {
            self.details_cache = None;
            return;
        }
        self.draw_details(cw, ch);
        match self.renderer.end_offscreen() {
            Some(bmp) => {
                self.details_cache = Some(bmp);
                self.details_cache_key = key;
            }
            None => self.details_cache = None,
        }
    }

    /// 加载指示画在胶囊左侧，但不吃 overlay 的透明度：胶囊淡出了它也要在。
    fn draw_details(&mut self, cw: f32, ch: f32) {
        if !self.details_visible() {
            return;
        }
        let pw = self.details_width_for(cw);
        if pw < 80.0 {
            return;
        }
        let d = self.dpi;
        let px = cw - pw;
        let pad = 18.0 * d;
        self.details_copy_hit = None;
        self.renderer
            .fill(rect(px, 0.0, pw, ch), Color::rgba(18, 18, 21, 0.97));
        self.renderer
            .line(px, 0.0, px, ch, Color::rgba(255, 255, 255, 0.10), 1.0);

        self.renderer
            .text(
                "详情",
                rect(px + pad, 70.0 * d, pw - pad * 2.0, 20.0 * d),
                13.0 * d,
                Color::rgba(255, 255, 255, 0.88),
                Align::Left,
            )
            .ok();

        let copy = rect(px + pw - pad - 64.0 * d, 70.0 * d, 64.0 * d, 22.0 * d);
        self.renderer
            .fill_round(copy, 6.0 * d, Color::rgba(255, 255, 255, 0.06));
        let copied = self
            .details_copied
            .map(|t| t.elapsed().as_secs_f32() < 1.0)
            .unwrap_or(false);
        self.renderer
            .text(
                if copied {
                    crate::i18n::t("已复制", "Copied")
                } else {
                    crate::i18n::t("复制信息", "Copy info")
                },
                rect(
                    copy.left,
                    copy.top,
                    copy.right - copy.left,
                    copy.bottom - copy.top,
                ),
                9.0 * d,
                Color::rgba(255, 255, 255, if copied { 0.90 } else { 0.52 }),
                Align::Center,
            )
            .ok();
        self.details_copy_hit = Some(copy);

        self.ensure_hist();
        let chart_w = pw - pad * 2.0;
        let chart = rect(px + pad, 104.0 * d, chart_w, chart_w * 0.5);
        self.renderer
            .fill_round(chart, 6.0 * d, Color::rgba(10, 10, 12, 0.75));
        self.renderer
            .stroke_round(chart, 6.0 * d, Color::rgba(255, 255, 255, 0.08), 1.0);
        if let Some(bmp) = &self.hist_bmp {
            self.renderer.image(
                bmp,
                rect(
                    chart.left + 1.0,
                    chart.top + 1.0,
                    chart.right - chart.left - 2.0,
                    chart.bottom - chart.top - 2.0,
                ),
                1.0,
                false,
            );
        } else {
            self.renderer
                .text(
                    "直方图计算中…",
                    rect(
                        chart.left,
                        chart.top,
                        chart.right - chart.left,
                        chart.bottom - chart.top,
                    ),
                    10.0 * d,
                    Color::rgba(255, 255, 255, 0.35),
                    Align::Center,
                )
                .ok();
        }

        // 滚动区
        let top = chart.bottom + 8.0 * d;
        let view_h = (ch - top - 8.0 * d).max(1.0);
        let label_w = 76.0 * d;
        let value_x = px + pad + label_w;
        let value_w = (pw - pad * 2.0 - label_w).max(40.0);
        let mut total = 0.0;
        let details_owned = self.details.clone();
        if let Some(details) = &details_owned {
            for sec in &details.sections {
                total += 26.0 * d;
                for (_, value) in &sec.rows {
                    let lines = wrap_detail_value(&mut self.renderer, value, value_w, 11.0 * d);
                    total += (lines.len() as f32 * 17.0 * d + 6.0 * d).max(26.0 * d);
                }
                total += 6.0 * d;
            }
            if !details.gps.is_empty() {
                total += 26.0 * d;
                if self.details_show_gps {
                    for (_, value) in &details.gps {
                        let lines = wrap_detail_value(&mut self.renderer, value, value_w, 11.0 * d);
                        total += (lines.len() as f32 * 17.0 * d + 6.0 * d).max(26.0 * d);
                    }
                    total += 24.0 * d;
                } else {
                    total += 32.0 * d;
                }
            }
        }
        self.details_max_scroll = (total - view_h).max(0.0);
        self.details_scroll = self.details_scroll.clamp(0.0, self.details_max_scroll);
        self.details_gps_hit = None;

        let clip = rect(px, top, pw, view_h);
        self.renderer.push_clip(clip);
        let mut y = top - self.details_scroll;
        if let Some(details) = &self.details {
            for sec in &details.sections {
                self.renderer
                    .text(
                        sec.title,
                        rect(px + pad, y + 2.0 * d, pw - pad * 2.0, 20.0 * d),
                        12.0 * d,
                        Color::rgba(255, 255, 255, 0.72),
                        Align::Left,
                    )
                    .ok();
                let lx = px + pad + 42.0 * d;
                self.renderer.line(
                    lx,
                    y + 15.0 * d,
                    px + pw - pad,
                    y + 15.0 * d,
                    Color::rgba(255, 255, 255, 0.07),
                    1.0,
                );
                y += 26.0 * d;
                for (label, value) in &sec.rows {
                    let lines = wrap_detail_value(&mut self.renderer, value, value_w, 11.0 * d);
                    let row_h = (lines.len() as f32 * 17.0 * d + 6.0 * d).max(26.0 * d);
                    self.renderer
                        .text(
                            label,
                            rect(px + pad, y + 1.0 * d, label_w - 8.0 * d, 16.0 * d),
                            9.5 * d,
                            Color::rgba(255, 255, 255, 0.40),
                            Align::Left,
                        )
                        .ok();
                    for (i, line) in lines.iter().enumerate() {
                        self.renderer
                            .text(
                                line,
                                rect(value_x, y + i as f32 * 17.0 * d, value_w, 18.0 * d),
                                11.0 * d,
                                Color::rgba(255, 255, 255, 0.82),
                                Align::Left,
                            )
                            .ok();
                    }
                    y += row_h;
                }
                y += 6.0 * d;
            }
            if !details.gps.is_empty() {
                self.renderer
                    .text(
                        crate::i18n::t("位置", "Location"),
                        rect(px + pad, y + 2.0 * d, pw - pad * 2.0, 20.0 * d),
                        12.0 * d,
                        Color::rgba(255, 255, 255, 0.72),
                        Align::Left,
                    )
                    .ok();
                y += 26.0 * d;
                if self.details_show_gps {
                    for (label, value) in &details.gps {
                        let lines = wrap_detail_value(&mut self.renderer, value, value_w, 11.0 * d);
                        let row_h = (lines.len() as f32 * 17.0 * d + 6.0 * d).max(26.0 * d);
                        self.renderer
                            .text(
                                label,
                                rect(px + pad, y + 1.0 * d, label_w - 8.0 * d, 16.0 * d),
                                9.5 * d,
                                Color::rgba(255, 255, 255, 0.40),
                                Align::Left,
                            )
                            .ok();
                        for (i, line) in lines.iter().enumerate() {
                            self.renderer
                                .text(
                                    line,
                                    rect(value_x, y + i as f32 * 17.0 * d, value_w, 18.0 * d),
                                    11.0 * d,
                                    Color::rgba(255, 255, 255, 0.82),
                                    Align::Left,
                                )
                                .ok();
                        }
                        y += row_h;
                    }
                    let hit = rect(px + pad, y, pw - pad * 2.0, 24.0 * d);
                    self.renderer
                        .text(
                            crate::i18n::t("点击隐藏位置", "Hide location"),
                            rect(
                                hit.left,
                                hit.top,
                                hit.right - hit.left,
                                hit.bottom - hit.top,
                            ),
                            9.5 * d,
                            Color::rgba(255, 255, 255, 0.38),
                            Align::Left,
                        )
                        .ok();
                    self.details_gps_hit = Some(hit);
                } else {
                    let hit = rect(px + pad, y, pw - pad * 2.0, 26.0 * d);
                    self.renderer
                        .fill_round(hit, 6.0 * d, Color::rgba(255, 255, 255, 0.06));
                    self.renderer
                        .text(
                            crate::i18n::t(
                                "位置信息已隐藏 · 点击显示",
                                "Location hidden · click to show",
                            ),
                            rect(
                                hit.left + 8.0 * d,
                                hit.top,
                                hit.right - hit.left - 16.0 * d,
                                hit.bottom - hit.top,
                            ),
                            9.5 * d,
                            Color::rgba(255, 255, 255, 0.48),
                            Align::Left,
                        )
                        .ok();
                    self.details_gps_hit = Some(hit);
                }
            }
        }
        self.renderer.pop_clip();

        if self.details_max_scroll > 0.5 {
            let track = rect(px + pw - 6.0 * d, top, 3.0 * d, view_h);
            self.renderer
                .fill_round(track, 1.5 * d, Color::rgba(255, 255, 255, 0.06));
            let th = (view_h * view_h / (view_h + self.details_max_scroll)).max(18.0 * d);
            let p = if self.details_max_scroll > 0.0 {
                self.details_scroll / self.details_max_scroll
            } else {
                0.0
            };
            self.renderer.fill_round(
                rect(
                    track.left,
                    top + p * (view_h - th),
                    track.right - track.left,
                    th,
                ),
                1.5 * d,
                Color::rgba(255, 255, 255, 0.24),
            );
        }
    }

    fn pixelated(&self) -> bool {
        if self.rot_anim.is_some() {
            return false;
        }
        let s = self.image_dims.0.max(self.image_dims.1);
        s > 0.0
            && s <= 128.0
            && self.view.zoom >= 2.0
            && (self.view.zoom - self.view.zoom.round()).abs() < 0.01
            && self.appear >= 0.999
            && (self.zoom_target - self.view.zoom).abs() < 0.002
            && self.prev.is_none()
    }

    fn trim_thumbs(&mut self) {
        // 按数量和估算显存字节共同限制，保持可见窗口附近；循环淘汰到水位。
        const MAX_COUNT: usize = 256;
        const MAX_BYTES: usize = 96 * 1024 * 1024;
        let thumb_bytes = |st: &ThumbState| match st {
            ThumbState::Ready { w, h, .. } => (*w as usize) * (*h as usize) * 4,
            _ => 0,
        };
        let mut total: usize = self.thumbs.values().map(thumb_bytes).sum();
        if self.thumbs.len() <= MAX_COUNT && total <= MAX_BYTES {
            return;
        }
        let lo = self.index.saturating_sub(64);
        let hi = (self.index + 64).min(self.folder.len());
        loop {
            if self.thumbs.len() <= MAX_COUNT && total <= MAX_BYTES {
                break;
            }
            let mut victim = None;
            for (path, state) in &self.thumbs {
                if matches!(state, ThumbState::Loading) {
                    continue;
                }
                let in_window = self
                    .folder
                    .iter()
                    .position(|p| p == path)
                    .map(|i| i >= lo && i < hi)
                    .unwrap_or(false);
                if !in_window {
                    let bmp = match state {
                        ThumbState::Ready { bmp, w, h } => Some((bmp.clone(), *w, *h)),
                        _ => None,
                    };
                    victim = Some((path.clone(), thumb_bytes(state), bmp));
                    break;
                }
            }
            let Some((path, bytes, bmp)) = victim else { break };
            self.thumbs.remove(&path);
            if let Some((bmp, w, h)) = bmp {
                self.renderer.recycle_bitmap(w, h, bmp);
            }
            total = total.saturating_sub(bytes);
        }
    }

    fn film_visible(&self) -> bool {
        self.folder.len() > 1 && !self.pinned_hidden && !self.too_narrow_film()
    }

    fn film_metrics(
        &self,
        cw: f32,
        ch: f32,
    ) -> (
        windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
        f32,
        f32,
        f32,
        f32,
    ) {
        let d = self.dpi;
        let bar_h = 44.0 * d;
        let m = 12.0 * d;
        let pad = 3.0 * d;
        let text_w = 54.0 * d;
        let slot_w = 56.0 * d;
        let slot_h = bar_h - 2.0 * pad;
        // 图少的时候把胶囊收窄并居中；最多占屏幕 70%
        let content = self.folder.len() as f32 * slot_w;
        let want = content + 2.0 * pad + text_w + 8.0 * d;
        let bar_w = want.min(cw * 0.70).min(cw - 2.0 * m);
        let bar_x = (cw - bar_w) * 0.5;
        let bar = rect(bar_x, ch - m - bar_h, bar_w, bar_h);
        let area_l = bar.left + pad;
        let area_r = bar.right - pad - text_w;
        (bar, area_l, area_r, slot_w, slot_h)
    }

    fn film_center_selected(&mut self) {
        if !self.film_visible() {
            return;
        }
        let (cw, ch) = self.content();
        let (_bar, al, ar, sw, _sh) = self.film_metrics(cw, ch);
        let view = (ar - al).max(1.0);
        let content = self.folder.len() as f32 * sw;
        let max_scroll = (content - view).max(0.0);
        let t = ((self.index as f32 + 0.5) * sw - view * 0.5).clamp(0.0, max_scroll);
        self.film.target = t;
        self.film.center_pending = false;
        self.strip_gen += 1;
        self.thumb_set_gen();
    }

    fn draw_status_pills(&mut self, vw: f32, vh: f32) {
        let d = self.dpi;
        let bottom = if self.film_visible() && self.film.reveal > 0.2 {
            64.0 * d
        } else {
            16.0 * d
        };
        let mut y = vh - bottom;
        let mut items: Vec<(String, f32)> = Vec::new();
        if self.scan_pending {
            items.push((
                crate::i18n::t("正在读取文件夹…", "Reading folder…").to_string(),
                self.overlay_alpha.max(0.40),
            ));
        }
        if let Some((text, at)) = &self.print_status {
            let t = at.elapsed().as_secs_f32();
            let a = if t < 3.2 {
                1.0
            } else {
                (1.0 - (t - 3.2) / 0.8).max(0.0)
            };
            if a > 0.0 {
                items.push((text.clone(), a));
            }
        }
        for (text, a) in items {
            let w = self.renderer.measure(&text, 10.5 * d) + 24.0 * d;
            let h = 24.0 * d;
            y -= h;
            let pill = rect((vw - w) * 0.5, y, w, h);
            self.renderer
                .fill_round(pill, 12.0 * d, Color::rgba(16, 16, 18, 0.72 * a));
            self.renderer
                .text(
                    &text,
                    rect(pill.left, pill.top, w, h),
                    10.5 * d,
                    Color::rgba(255, 255, 255, 0.88 * a),
                    Align::Center,
                )
                .ok();
            y -= 6.0 * d;
        }
    }

    fn draw_filmstrip(&mut self, cw: f32, ch: f32) {
        let visible = self.film_visible();
        if !visible && self.film.reveal <= 0.001 {
            self.film.slots.clear();
            return;
        }
        if self.folder.len() < 2 {
            self.film.slots.clear();
            return;
        }
        let d = self.dpi;
        let (target, area_l, area_r, slot_w, slot_h) = self.film_metrics(cw, ch);
        if self.film.center_pending {
            self.film_center_selected();
        }
        let view = (area_r - area_l).max(1.0);
        let content = self.folder.len() as f32 * slot_w;
        let max_scroll = (content - view).max(0.0);
        self.film.target = self.film.target.clamp(0.0, max_scroll);
        self.film.scroll = self.film.scroll.clamp(0.0, max_scroll);

        let e = ease_out_cubic(self.film.reveal);
        // 收起时留一条粗线，提示这里可以拉出导航栏
        if visible && e < 0.99 {
            let lw = 80.0 * d;
            let lh = 6.0 * d;
            self.renderer.fill_round(
                rect((cw - lw) * 0.5, ch - 10.0 * d, lw, lh),
                lh * 0.5,
                Color::rgba(255, 255, 255, 0.35 * (1.0 - e)),
            );
        }
        if e <= 0.001 {
            self.film.slots.clear();
            return;
        }

        // 从屏幕下方滑上来
        let y = (ch + 2.0 * d) + (target.top - (ch + 2.0 * d)) * e;
        let bar = rect(
            target.left,
            y,
            target.right - target.left,
            target.bottom - target.top,
        );
        self.film.bar = bar;

        self.renderer
            .fill_round(bar, 10.0 * d, Color::rgba(16, 16, 18, 0.92));
        self.renderer
            .stroke_round(bar, 10.0 * d, Color::rgba(255, 255, 255, 0.14), 1.0);

        self.film.slots.clear();
        let first = ((self.film.scroll / slot_w).floor() as isize - 1).max(0) as usize;
        let last = (((self.film.scroll + view) / slot_w).ceil() as isize + 1)
            .min(self.folder.len() as isize)
            .max(0) as usize;
        let target_px = (slot_h * 2.0).clamp(96.0, 320.0) as u32;
        let mut missing: Vec<(usize, PathBuf)> = Vec::new();
        let pad = 2.5 * d;
        let gap = 2.0 * d;

        // 只画内容区里的槽位；first/last 各多取一个用于平滑滚动，
        // 不裁掉的话会从胶囊两端露出去。
        self.renderer.push_clip(rect(
            area_l,
            bar.top + 1.0 * d,
            (area_r - area_l).max(1.0),
            (bar.bottom - bar.top - 2.0 * d).max(1.0),
        ));
        for i in first..last {
            let x = area_l + i as f32 * slot_w - self.film.scroll;
            let slot = rect(x + gap * 0.5, bar.top + 3.0 * d, slot_w - gap, slot_h);
            let selected = i == self.ui_index;
            self.renderer.fill_round(
                slot,
                4.0 * d,
                Color::rgba(255, 255, 255, if selected { 0.13 } else { 0.05 }),
            );

            let path = self.folder[i].clone();
            match self.thumbs.get(&path) {
                Some(ThumbState::Ready { bmp, w, h }) => {
                    let max_w = (slot.right - slot.left - pad * 2.0).max(1.0);
                    let max_h = (slot.bottom - slot.top - pad * 2.0).max(1.0);
                    let sc = (max_w / *w as f32).min(max_h / *h as f32);
                    let iw = *w as f32 * sc;
                    let ih = *h as f32 * sc;
                    let dst = rect(
                        slot.left + (slot.right - slot.left - iw) * 0.5,
                        slot.top + (slot.bottom - slot.top - ih) * 0.5,
                        iw,
                        ih,
                    );
                    self.renderer.image(bmp, dst, 1.0, false);
                }
                _ => missing.push((i, path)),
            }
            if selected {
                self.renderer.stroke_round(
                    slot,
                    4.0 * d,
                    Color::rgba(255, 255, 255, 0.82),
                    1.5 * d,
                );
            }
            if slot.right > area_l && slot.left < area_r {
                self.film.slots.push((i, slot));
            }
        }
        self.renderer.pop_clip();

        let idx = format!("{} / {}", self.ui_index + 1, self.folder.len());
        self.renderer
            .text(
                &idx,
                rect(
                    area_r + 3.0 * d,
                    bar.top,
                    bar.right - area_r - 6.0 * d,
                    bar.bottom - bar.top,
                ),
                10.0 * d,
                Color::rgba(255, 255, 255, 0.62),
                Align::Center,
            )
            .ok();

        // 滚动动画未停时先不请求，避免把沿途经过的槽位灌进队列。
        if (self.film.scroll - self.film.target).abs() <= 0.5 {
            missing.sort_by_key(|(i, _)| {
                ((*i as isize - self.index as isize).abs(), *i)
            });
            for (_, path) in missing {
                self.thumbs.insert(path.clone(), ThumbState::Loading);
                self.thumb_request(path, target_px);
            }
        }
    }

    fn film_slot_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.film_visible() || self.film.reveal < 0.5 || !rect_contains(self.film.bar, x, y) {
            return None;
        }
        self.film
            .slots
            .iter()
            .find(|(_, r)| rect_contains(*r, x, y))
            .map(|(i, _)| *i)
    }

    fn draw_load_mark(&mut self) {
        let now = Instant::now();
        let d = self.dpi;
        let layout = self.layout();
        let r = 10.0 * d;
        let (cw, _) = self.client();
        // 胶囊可见时贴左侧，隐藏时滑到右上角；跟随 overlay_alpha 平滑移动。
        let left = layout.capsule.left - 8.0 * d - r;
        let right = cw - 12.0 * d - r;
        let cx = right + (left - right) * self.overlay_alpha;
        let cy = layout.capsule.top + 13.0 * d;

        match self.load_mark {
            LoadMark::Idle | LoadMark::Pending { .. } => {}
            LoadMark::Failed => {
                self.draw_mark_disc(cx, cy, r, 1.0);
                let amber = Color::rgba(255, 193, 92, 0.95);
                self.renderer
                    .line(cx, cy - 3.2 * d, cx, cy + 1.2 * d, amber, 1.6 * d);
                self.renderer.fill_round(
                    rect(cx - 1.0 * d, cy + 3.0 * d, 2.0 * d, 2.0 * d),
                    1.0 * d,
                    amber,
                );
            }
            LoadMark::Spinning { since, .. } | LoadMark::Rotating { since } => {
                let t = now.duration_since(since).as_secs_f32();
                let a = (t / 0.10).min(1.0);
                self.draw_mark_disc(cx, cy, r, a);
                self.draw_spinner(cx, cy, a, t);
                if matches!(self.load_mark, LoadMark::Rotating { .. }) {
                    let text = crate::i18n::t("旋转中…", "Rotating…");
                    let tw = self.renderer.measure(text, 10.5 * d) + 18.0 * d;
                    let pill = rect(cx - r - 6.0 * d - tw, cy - 11.0 * d, tw, 22.0 * d);
                    self.renderer
                        .fill_round(pill, 11.0 * d, Color::rgba(16, 16, 18, 0.55 * a));
                    self.renderer
                        .text(
                            text,
                            rect(pill.left, pill.top, tw, 22.0 * d),
                            10.5 * d,
                            Color::rgba(255, 255, 255, 0.86 * a),
                            Align::Center,
                        )
                        .ok();
                }
            }
            LoadMark::Done { since, spin } => {
                let t = now.duration_since(since).as_secs_f32();
                let a = if t < 0.10 {
                    t / 0.10
                } else if t < LOAD_CHECK_HOLD {
                    1.0
                } else {
                    (1.0 - (t - LOAD_CHECK_HOLD) / LOAD_CHECK_FADE).max(0.0)
                };
                self.draw_mark_disc(cx, cy, r, a);
                if t < 0.10 {
                    // 转圈和对勾交叉淡出，别让中间空一拍
                    let spin_t = now.duration_since(spin).as_secs_f32();
                    self.draw_spinner(cx, cy, 1.0 - t / 0.10, spin_t);
                }
                self.draw_check(cx, cy, a, (t / 0.14).min(1.0));
            }
        }
    }

    fn draw_mark_disc(&mut self, cx: f32, cy: f32, r: f32, a: f32) {
        self.renderer.fill_round(
            rect(cx - r, cy - r, r * 2.0, r * 2.0),
            r,
            Color::rgba(16, 16, 18, 0.55 * a),
        );
    }

    fn draw_spinner(&mut self, cx: f32, cy: f32, a: f32, t: f32) {
        let d = self.dpi;
        let n = 8;
        let orbit = 5.0 * d;
        let rr = 1.15 * d;
        let phase = if self.animations {
            (t * 0.85).fract()
        } else {
            0.0
        };
        for i in 0..n {
            let f = i as f32 / n as f32;
            let ang = (f + phase) * std::f32::consts::TAU;
            let x = cx + ang.cos() * orbit;
            let y = cy + ang.sin() * orbit;
            let k = (i as f32 + 1.0) / n as f32;
            let al = if self.animations {
                0.16 + 0.84 * k * k
            } else {
                0.60
            };
            self.renderer.fill_round(
                rect(x - rr, y - rr, rr * 2.0, rr * 2.0),
                rr,
                Color::rgba(255, 255, 255, al * a),
            );
        }
    }

    fn draw_check(&mut self, cx: f32, cy: f32, a: f32, progress: f32) {
        let d = self.dpi;
        let p = [
            (cx - 3.7 * d, cy + 0.1 * d),
            (cx - 1.1 * d, cy + 2.5 * d),
            (cx + 4.0 * d, cy - 2.9 * d),
        ];
        let l1 = ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt();
        let l2 = ((p[2].0 - p[1].0).powi(2) + (p[2].1 - p[1].1).powi(2)).sqrt();
        let color = Color::rgba(255, 255, 255, 0.92 * a);
        let w = 1.8 * d;
        let mut left = (l1 + l2) * progress.clamp(0.0, 1.0);
        if left <= 0.0 {
            return;
        }
        let f1 = (left / l1).min(1.0);
        self.renderer.line(
            p[0].0,
            p[0].1,
            p[0].0 + (p[1].0 - p[0].0) * f1,
            p[0].1 + (p[1].1 - p[0].1) * f1,
            color,
            w,
        );
        left -= l1 * f1;
        if left > 0.0 {
            let f2 = (left / l2).min(1.0);
            self.renderer.line(
                p[1].0,
                p[1].1,
                p[1].0 + (p[2].0 - p[1].0) * f2,
                p[1].1 + (p[2].1 - p[1].1) * f2,
                color,
                w,
            );
        }
    }

    fn tick_housekeeping(&mut self, now: Instant) {
        // WUC 亚克力模糊拖动防抖。
        if let Some(at) = self.wuc_blur_at {
            if now >= at {
                self.wuc_blur_at = None;
                if let Some(v) = self.wuc_blur_pending.take() {
                    self.renderer.set_wuc_blur(v);
                }
            }
        }
        // 拖动中若异常退出未抬起，低频兜底落盘，避免丢设置。
        if self.settings_changed_live
            && !self.settings_ui.is_adjusting()
            && now.duration_since(self.settings_live_since) >= Duration::from_millis(800)
        {
            self.apply_settings_commit(SettingsAction::Changed);
        }
        // 低内存通知：立即收缩缓存并暂停低优先级预取。
        if now.duration_since(self.last_mem_check) >= Duration::from_millis(500) {
            self.last_mem_check = now;
            let mut signaled = false;
            if let Some(h) = self.mem_notify {
                let mut b = windows_core::BOOL(0);
                if unsafe { QueryMemoryResourceNotification(h, &mut b).is_ok() } {
                    signaled = b.as_bool();
                }
            }
            let low = signaled || crate::prefetch::memory_available() < 384 * 1024 * 1024;
            if low != self.memory_low {
                self.memory_low = low;
                log::line(&format!("memory low={low}"));
                if low {
                    self.shrink_caches(true, "low-memory");
                } else if let Some(p) = self.prefetch.as_ref() {
                    p.set_paused(false);
                }
            }
        }
        // 失焦较久后回收非必要缓存；重新激活会恢复按需重建。
        if !self.active && !self.inactive_reclaimed && self.last_input.elapsed() > Duration::from_secs(30) {
            self.inactive_reclaimed = true;
            self.shrink_caches(false, "inactive");
        }
        self.tick_prefetch(now);
        if log::bench_enabled() && now.duration_since(self.bench_mem_at) >= Duration::from_secs(1) {
            self.bench_mem_at = now;
            let (ws, peak) = process_memory_info();
            self.bench_peak_ws = self.bench_peak_ws.max(ws);
            let tile = self.tile_ring.memory_bytes();
            self.bench_peak_tile = self.bench_peak_tile.max(tile);
            let hits = self.tile_ring.hits;
            let misses = self.tile_ring.misses;
            let requests = self.tile_ring.requests;
            let uploads = self.tile_ring.uploads;
            let ratio = if hits + misses > 0 {
                hits as f64 / (hits + misses) as f64
            } else {
                0.0
            };
            let moves_per_frame = if self.pointer_frames > 0 {
                self.pointer_moves as f64 / self.pointer_frames as f64
            } else {
                0.0
            };
            log::line(&format!(
                "bench mem ws={:.1}MB peak={:.1}MB proc_peak={:.1}MB tile={:.1}MB tile_peak={:.1}MB hits={} misses={} hit_ratio={:.2} req={} upload={} evict={} ptr_moves/frame={:.1}",
                ws as f64 / 1048576.0,
                peak as f64 / 1048576.0,
                self.bench_peak_ws as f64 / 1048576.0,
                tile as f64 / 1048576.0,
                self.bench_peak_tile as f64 / 1048576.0,
                hits,
                misses,
                ratio,
                requests,
                uploads,
                self.tile_ring.evictions,
                moves_per_frame
            ));
            self.pointer_moves = 0;
            self.pointer_frames = 0;
        }
    }

    fn shrink_caches(&mut self, strong: bool, reason: &str) {
        log::line(&format!("shrink caches reason={reason} strong={strong}"));
        if let Some(p) = self.prefetch.as_ref() {
            if strong {
                p.set_paused(true);
            } else {
                p.clear();
            }
        }
        self.tile_ring.trim_inactive(&mut self.renderer, strong);
        self.prev = None;
        self.crop = None;
        self.loupe_view = None;
        self.renderer.trim_caches();
        if self.pano_active {
            self.renderer.pano_clear();
            self.pano_ready = false;
        }
        if strong {
            crate::bufpool::trim();
            self.details_mem.clear();
            self.details_mem_order.clear();
            self.decoder.trim();
            if let Some(d) = self.loupe_decoder.as_ref() {
                d.trim();
                self.loupe_gen += 1;
            }
            if let Some(d) = self.pano_decoder.as_ref() {
                d.trim();
            }
            // 大图 CPU 像素副本让出内存；图片模糊背景模式保留。
            if self.effective_background() != BackgroundMode::ImageBlur {
                if let Some(f) = self.frame.as_mut() {
                    if f.pixels.len() > 16 * 1024 * 1024 {
                        f.pixels = std::sync::Arc::new(Vec::new());
                    }
                }
            }
            if self.gif.is_some() {
                self.gif = None;
            }
        }
        // 缩略图只保留当前可见窗口附近，Loading/Failed 状态保留避免反复排队。
        self.trim_thumbs();
        self.invalidate();
    }

    fn tick_prefetch(&mut self, now: Instant) {
        if self.memory_low {
            return;
        }
        let stable = self
            .frame
            .as_ref()
            .map(|f| !f.is_preview)
            .unwrap_or(false)
            && !self.pano_active
            && self.gif.is_none()
            && self.nav_hold.is_none()
            && self.drag.is_none()
            && self.zoom_anim.is_none()
            && (self.zoom_target - self.view.zoom).abs() < 0.004
            && !self.tile_ring.has_pending()
            && self.closing.is_none()
            && self.last_input.elapsed() >= Duration::from_millis(240);
        if !stable {
            return;
        }
        let key = (self.path.clone(), self.gen, self.index);
        let need_preview = self.prefetch_armed.as_ref() != Some(&key);
        let need_details =
            self.details_open && self.details_prefetch_armed.as_ref() != Some(&key);
        if !need_preview && !need_details {
            return;
        }
        let len = self.folder.len();
        if len < 2 || self.index >= len {
            return;
        }
        let wrap = self.settings.wrap;
        let mut paths = Vec::new();
        let prev = if self.index > 0 {
            Some(self.index - 1)
        } else if wrap {
            Some(len - 1)
        } else {
            None
        };
        let next = if self.index + 1 < len {
            Some(self.index + 1)
        } else if wrap {
            Some(0)
        } else {
            None
        };
        if let Some(i) = prev {
            paths.push(self.folder[i].clone());
        }
        if let Some(i) = next {
            let p = self.folder[i].clone();
            if !paths.iter().any(|x| x == &p) {
                paths.push(p);
            }
        }
        if paths.is_empty() {
            return;
        }
        if need_preview {
            self.prefetch_armed = Some(key.clone());
            log::line(&format!("prefetch request n={}", paths.len()));
            let worker = self
                .prefetch
                .get_or_insert_with(crate::prefetch::PrefetchWorker::spawn);
            worker.request(paths.clone());
        }
        if need_details {
            self.details_prefetch_armed = Some(key);
            let missing: Vec<PathBuf> = paths
                .into_iter()
                .filter(|p| !self.details_mem.contains_key(&crate::details::cache_key(p)))
                .collect();
            if !missing.is_empty() {
                self.details_worker.prefetch(missing);
            }
        }
        let _ = now;
    }

    fn tick(&mut self) {
        let now = Instant::now();
        self.pointer_frames = self.pointer_frames.saturating_add(1);
        self.poll_details_worker();
        if self.tile_ring.has_pending() {
            self.poll_tile_ring();
        }
        // tile 上传后按到达时间逐帧推进 160ms 淡入；没有其他动画时也必须主动重绘。
        if self.tile_ring.is_fading() {
            self.invalidate();
        }
        self.tick_housekeeping(now);
        if self.settings_ui.open && self.settings_hwnd.is_none() {
            self.open_settings_window();
        }
        // 切换全屏/窗口的屏幕快照至少保留 3 帧，等新内容真正上屏
        if let Some((h, at)) = self.cover_pending {
            let hold = std::env::var("MICASA_COVER_HOLD")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(50);
            if at.elapsed() >= Duration::from_millis(hold) {
                self.cover_pending = None;
                self.draw();
                crate::window::flush_composition();
                crate::window::hide_cover(h);
                crate::window::flush_composition();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        self.poll_glass_worker();
        if self.glass_prev.is_some() {
            self.glass_xfade = (self.glass_xfade + dt / 0.22).min(1.0);
            if self.glass_xfade >= 1.0 {
                self.glass_xfade = 1.0;
                self.glass_prev = None;
            }
            self.invalidate();
        }
        if now >= self.next_theme_check {
            self.next_theme_check = now + Duration::from_secs(10);
            self.refresh_acrylic_look();
        }
        self.tick_glass_fade(now);
        if self.glass_drop_pending
            && self.glass_fade_start.is_none()
            && self.glass_fade >= 0.999
        {
            self.finish_glass_drop();
        }
        if self.glass_refresh_after_cover
            && self.cover_pending.is_none()
            && !self.in_toggle
        {
            self.glass_refresh_after_cover = false;
            if self.background_is_glass() {
                self.glass_reveal_after_refresh = true;
                let ok = self.request_glass_refresh();
                log::line(&format!("glass bg requested after cover={ok}"));
                if !ok {
                    self.glass_reveal_after_refresh = false;
                    self.glass_fade_to(0.0);
                }
            }
        }
        if let Some(at) = self.glass_refresh_at {
            if now >= at {
                self.glass_refresh_at = None;
                if self.background_is_glass()
                    && !self.glass_dragging
                    && !self.in_toggle
                    && self.cover_pending.is_none()
                    && !self.glass_refresh_after_cover
                {
                    let ok = self.request_glass_refresh();
                    log::line(&format!("glass bg requested after resize={ok}"));
                    self.invalidate();
                }
            }
        }
        if self.pano_active && self.pano_auto {
            // 非常缓慢的自动环视；只有拖动、点击或滚轮才停，
            // 鼠标悬停移动不打断，否则用户一动鼠标就看不到转动。
            self.pano_yaw = (self.pano_yaw + self.pano_auto_dir * 0.02 * dt)
                .rem_euclid(std::f32::consts::TAU);
            self.invalidate();
        }
        self.advance_gif(now);
        if self.menu_open || self.about_open || self.closing.is_some() {
            self.stop_nav_hold();
        } else {
            self.tick_nav_hold(now);
            self.tick_loupe(now);
        }
        if let Some((_, at)) = self.zoom_hint {
            if at.elapsed().as_secs_f32() >= 1.0 {
                self.zoom_hint = None;
            } else {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
        if let Some(at) = self.details_copied {
            if at.elapsed().as_secs_f32() >= 1.0 {
                self.details_copied = None;
            } else {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }

        // 加载指示状态推进：延迟出现 -> 转圈 -> 对勾 -> 消失
        let mark_before = self.load_mark;
        self.load_mark = match self.load_mark {
            LoadMark::Pending { since } if now.duration_since(since) >= LOAD_DELAY => {
                LoadMark::Spinning {
                    since: now,
                    settle: None,
                }
            }
            LoadMark::Spinning {
                since,
                settle: Some(at),
            } if now >= at => LoadMark::Done {
                since: now,
                spin: since,
            },
            LoadMark::Done { since, .. }
                if now.duration_since(since).as_secs_f32() >= LOAD_CHECK_HOLD + LOAD_CHECK_FADE =>
            {
                LoadMark::Idle
            }
            other => other,
        };
        if self.load_mark != mark_before {
            log::line(match self.load_mark {
                LoadMark::Spinning { .. } => "mark spin",
                LoadMark::Done { .. } => "mark check",
                LoadMark::Idle => "mark idle",
                LoadMark::Failed => "mark fail",
                LoadMark::Pending { .. } => "mark pending",
                LoadMark::Rotating { .. } => "mark rotating",
            });
        }
        if self.load_mark != mark_before
            || matches!(
                self.load_mark,
                LoadMark::Spinning { .. } | LoadMark::Done { .. } | LoadMark::Rotating { .. }
            )
        {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        if let Some(a) = self.rot_anim {
            if a.start.elapsed() >= Duration::from_millis(200) {
                self.rot_anim = None;
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        if let Some((_, at)) = self.print_status {
            if at.elapsed().as_secs_f32() >= 4.0 {
                self.print_status = None;
            } else {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
        if self.pano_active {
            let diff = self.pano_fov_target - self.pano_fov;
            if diff.abs() > 0.0005 {
                let k = 1.0 - (-dt * 16.0).exp();
                self.pano_fov += diff * k;
                if (self.pano_fov_target - self.pano_fov).abs() < 0.0005 {
                    self.pano_fov = self.pano_fov_target;
                }
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }

        if self.prev.is_some() && self.frame.is_some() {
            self.transition = (self.transition + dt / self.transition_dur).min(1.0);
            if self.transition >= 1.0 {
                self.prev = None;
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        if let Some((t0, step)) = self.dbl_test {
            let el = now.duration_since(t0).as_secs_f32();
            let next = 2.0 + step as f32 * 0.35;
            if step < 3 && el > next {
                self.dbl_test = Some((t0, step + 1));
                post_nc_click(self.hwnd);
            }
        }

        if let Some((t0, step)) = self.flow {
            let el = now.duration_since(t0).as_secs_f32();
            if step == 0 && el > 1.5 {
                self.flow = Some((t0, 1));
                self.toggle_mode();
            } else if step == 1 && el > 2.5 {
                self.flow = Some((t0, 2));
                unsafe {
                    // 模拟用户把窗口最大化，再切回全屏
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        self.hwnd,
                        windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE,
                    );
                }
            } else if step == 2 && el > 4.0 {
                self.flow = None;
                self.toggle_mode();
                if let Some(p) = std::env::var_os("MICASA_SHOT2") {
                    self.shot_path = Some(p.to_string_lossy().to_string());
                    self.shot_done = false;
                }
            }
        }

        if let Some(t) = self.toggle_at {
            if now >= t {
                self.toggle_at = None;
                self.toggle_mode();
                self.toggle_mode();
                if let Some(p) = std::env::var_os("MICASA_SHOT2") {
                    self.shot_path = Some(p.to_string_lossy().to_string());
                    self.shot_done = false;
                }
            }
        }

        // 只有画面已经在屏幕上时才推进出现动画，否则解码期间就播完了
        if self.appear < 1.0 && self.closing.is_none() && self.frame.is_some() {
            self.appear = (self.appear + dt / self.appear_dur.max(0.01)).min(1.0);
            if std::env::var_os("MICASA_ANIMLOG").is_some() {
                let step = (self.appear * 4.0) as u8;
                if step > self.anim_logged {
                    self.anim_logged = step;
                    log::line(&format!(
                        "anim appear={:.2} dt={:.4} zoom={:.4}",
                        self.appear, dt, self.view.zoom
                    ));
                }
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        if self.closing.is_some() {
            self.appear -= dt / 0.16;
            if self.appear <= 0.0 {
                crate::window::close(self.hwnd);
                return;
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        // 平移轻微惯性：短时间指数减速，距离很小。
        if self.drag.is_none() && !self.pano_active {
            let speed_img = (self.pan_vel_x * self.pan_vel_x + self.pan_vel_y * self.pan_vel_y).sqrt();
            if speed_img > 0.001 {
                let tau = 0.105_f64;
                let dtf = dt as f64;
                let decay = (-dtf / tau).exp();
                let factor = tau * (1.0 - decay);
                self.view.cx += self.pan_vel_x * factor;
                self.view.cy += self.pan_vel_y * factor;
                self.pan_vel_x *= decay;
                self.pan_vel_y *= decay;
                let speed_screen = (self.pan_vel_x * self.pan_vel_x + self.pan_vel_y * self.pan_vel_y).sqrt()
                    * self.view.zoom;
                if speed_screen < 12.0 {
                    self.pan_vel_x = 0.0;
                    self.pan_vel_y = 0.0;
                }
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }

        // 双击/快捷键：整体插值
        if let Some(mut a) = self.zoom_anim {
            // 第一帧才开始计时，避免点击到首个 tick 的延迟变成首帧跳跃。
            let start = *a.start.get_or_insert(now);
            let p = (now.duration_since(start).as_secs_f32() / a.dur).min(1.0);
            let e = match a.ease {
                ZoomEase::Out => ease_out_cubic(p),
                ZoomEase::Smooth => ease_in_out_cubic(p),
                ZoomEase::Responsive => ease_responsive(p),
            } as f64;
            let z = a.z0 + (a.z1 - a.z0) * e;
            let mut cx = a.cx0 + (a.cx1 - a.cx0) * e;
            let mut cy = a.cy0 + (a.cy1 - a.cy0) * e;
            if let Some(s) = a.screen {
                let t = p as f64;
                let h00 = 2.0 * t * t * t - 3.0 * t * t + 1.0;
                let h10 = t * t * t - 2.0 * t * t + t;
                let h01 = -2.0 * t * t * t + 3.0 * t * t;
                let px = h00 * s.p0.0 + h10 * s.m0.0 + h01 * s.p1.0;
                let py = h00 * s.p0.1 + h10 * s.m0.1 + h01 * s.p1.1;
                cx = s.iw * 0.5 - (px - s.vw * 0.5) / z;
                cy = s.ih * 0.5 - (py - s.vh * 0.5) / z;
            } else if let Some((ix, iy, dx, dy)) = a.anchor {
                // 只走锚点路径，终点自然等于 cx1/cy1；不再做两段式混合。
                cx = ix - dx / z;
                cy = iy - dy / z;
            }
            self.view.zoom = z;
            self.view.cx = cx;
            self.view.cy = cy;
            if p >= 1.0 {
                self.view.zoom = a.z1;
                self.view.cx = a.cx1;
                self.view.cy = a.cy1;
                self.zoom_anim = None;
            } else {
                self.zoom_anim = Some(a);
            }
            if std::env::var_os("MICASA_ANIMLOG").is_some() {
                log::line(&format!(
                    "zanim {:.4} cx={:.1} cy={:.1}",
                    self.view.zoom, self.view.cx, self.view.cy
                ));
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        } else if (self.zoom_target - self.view.zoom).abs() > 0.0005 {
            let (vw, vh) = self.content();
            let dx = self.zoom_anchor.0 - vw as f64 * 0.5;
            let dy = self.zoom_anchor.1 - vh as f64 * 0.5;
            let ix = self.view.cx + dx / self.view.zoom;
            let iy = self.view.cy + dy / self.view.zoom;
            // log 空间平滑，缩放速度不受当前倍率影响，带一点柔和收尾。
            let k = 1.0 - (-dt as f64 * 9.0).exp();
            let lz = self.view.zoom.max(1e-9).ln();
            let ltz = self.zoom_target.max(1e-9).ln();
            let next = (lz + (ltz - lz) * k).exp();
            self.view.zoom = next;
            self.view.cx = ix - dx / next;
            self.view.cy = iy - dy / next;
            if std::env::var_os("MICASA_ANIMLOG").is_some() {
                log::line(&format!(
                    "zoomanim z={:.4}->{:.4} cx={:.1} cy={:.1}",
                    self.view.zoom, self.zoom_target, self.view.cx, self.view.cy
                ));
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        } else if (self.zoom_target - self.view.zoom).abs() > 0.0 {
            // 收敛后精确吸附，避免 is_fit 判定失败导致双击失灵
            self.view.zoom = self.zoom_target;
        }

        let film_target = if self.film_visible() && (self.settings.nav_bar || self.film.near) {
            1.0
        } else {
            0.0
        };
        if (self.film.reveal - film_target).abs() > 0.002 {
            let k = 1.0 - (-dt * 18.0).exp();
            self.film.reveal += (film_target - self.film.reveal) * k;
            if (self.film.reveal - film_target).abs() <= 0.002 {
                self.film.reveal = film_target;
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        if (self.film.scroll - self.film.target).abs() > 0.4 {
            let k = 1.0 - (-dt * 18.0).exp();
            self.film.scroll += (self.film.target - self.film.scroll) * k;
            if (self.film.scroll - self.film.target).abs() <= 0.4 {
                self.film.scroll = self.film.target;
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        let idle = match self.settings.overlay_idle.duration() {
            Some(t) => self.last_input.elapsed() > t,
            None => false,
        };
        let modal = self.menu_open || self.about_open || self.help_open;
        let target = if modal {
            1.0
        } else if self.pinned_hidden || idle {
            0.0
        } else {
            1.0
        };
        if (self.overlay_alpha - target).abs() > 0.01 {
            let k = 1.0 - (-dt * 16.0).exp();
            self.overlay_alpha += (target - self.overlay_alpha) * k;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        // 放大后用高分辨率 tile 环替代视口裁剪；不支持裁剪的格式保留整图精修
        if !self.pano_active {
            if self.crop_supported() {
                self.update_tile_ring();
            } else if (self.zoom_target - self.view.zoom).abs() < 0.01 {
                if let Some(loaded) = &self.frame {
                // 预览帧只是占位，不要为它触发精修，否则会和主图解码打架
                // GIF 动画也不精修，否则会退回静态帧
                if !loaded.is_preview && self.gif.is_none() {
                    let (vw, vh) = self.content();
                    let _ = (vw, vh);
                    // 屏幕上整图的显示尺寸；位图小于它就是在放大显示
                    let display_max = (self.image_dims.0 * self.view.zoom)
                        .max(self.image_dims.1 * self.view.zoom);
                    let mut want = (display_max * 1.1).min(8192.0) as u32;
                    // 100% 及以上必须是原图
                    if self.view.zoom >= 1.0 {
                        want = loaded.full_side.min(8192);
                    }
                    let decoded = loaded.width.max(loaded.height);
                    // 已经解到原图尺寸就不再请求，否则小图会被反复重解
                    if want <= loaded.full_side
                        && want > decoded
                        && want > self.requested_side + 256
                    {
                        log::line(&format!(
                            "refine request want={want} zoom={:.4} target={:.4} decoded={decoded}",
                            self.view.zoom, self.zoom_target
                        ));
                        self.requested_side = want;
                        self.begin_load();
                        self.decoder
                            .refine(self.path.clone(), self.gen, want, self.page);
                    }
                }
            }
        }
    }

        // 高清 tile / 一次性缓存 builder 加载期间同样显示加载圆圈（延迟 150ms 后出现，
        // 可见视口所有层级就绪后再切对勾；外圈预取不单独触发/拖延圆圈）。
        let tile_loading = self.tile_ring.visible_loading()
            || (self.tile_layer_strength() > 0.001
                && crate::tilecache::is_building(&self.path));
        if tile_loading {
            self.begin_load();
            self.tile_load_active = true;
        } else if self.tile_load_active {
            if matches!(
                self.load_mark,
                LoadMark::Pending { .. } | LoadMark::Spinning { .. }
            ) {
                self.settle_load(now);
            }
            self.tile_load_active = false;
        }
        self.update_tick_schedule(now);
    }

    fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.last_input = Instant::now();
        if self.about_open {
            let hand = self
                .about_link
                .map(|r| rect_contains(r, x, y))
                .unwrap_or(false)
                || self
                    .about_close
                    .map(|r| rect_contains(r, x, y))
                    .unwrap_or(false);
            let cur = if hand {
                windows::Win32::UI::WindowsAndMessaging::IDC_HAND
            } else {
                windows::Win32::UI::WindowsAndMessaging::IDC_ARROW
            };
            unsafe {
                if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, cur) {
                    SetCursor(Some(h));
                }
            }
            return;
        }
        if self.help_open {
            let hand = self
                .help_close
                .map(|r| rect_contains(r, x, y))
                .unwrap_or(false);
            let cur = if hand {
                windows::Win32::UI::WindowsAndMessaging::IDC_HAND
            } else {
                windows::Win32::UI::WindowsAndMessaging::IDC_ARROW
            };
            unsafe {
                if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, cur) {
                    SetCursor(Some(h));
                }
            }
            return;
        }
        if self.menu_open {
            let hover = self
                .menu_rects
                .iter()
                .find(|(r, _)| rect_contains(*r, x, y))
                .map(|(_, id)| *id);
            if hover != self.menu_hover {
                self.menu_hover = hover;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            let cur = if hover.is_some() || rect_contains(self.menu_panel, x, y) {
                windows::Win32::UI::WindowsAndMessaging::IDC_HAND
            } else {
                windows::Win32::UI::WindowsAndMessaging::IDC_ARROW
            };
            unsafe {
                if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, cur) {
                    SetCursor(Some(h));
                }
            }
            return;
        }
        if self.loupe_active && !self.loupe_pinned && !self.pano_active {
            self.loupe_cursor = Some((x, y));
            self.invalidate();
            return;
        }
        if let Some((sx, sy)) = self.title_drag {
            if (x - sx).abs() > 4.0 || (y - sy).abs() > 4.0 {
                crate::log::line("title drag -> native move");
                self.title_drag = None;
                let mut pt = POINT {
                    x: x as i32,
                    y: y as i32,
                };
                unsafe {
                    let _ = ReleaseCapture();
                    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut pt);
                }
                // 不能在 with_app 借用期间同步进入系统移动循环：那样嵌套的
                // WM_ENTERSIZEMOVE / WM_TIMER / WM_PAINT 都会被重入保护丢掉。
                self.pending_native_move = Some(pt);
            }
            return;
        }

        if self
            .codec_buttons
            .iter()
            .any(|(r, _)| rect_contains(*r, x, y))
        {
            unsafe {
                if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(
                    None,
                    windows::Win32::UI::WindowsAndMessaging::IDC_HAND,
                ) {
                    SetCursor(Some(h));
                }
            }
            return;
        }
        if self.details_open {
            let (cw, _) = self.client();
            let px = cw - self.details_width_for(cw);
            if x >= px && self.hit_button(x, y).is_none() {
                let hand = self
                    .details_gps_hit
                    .map(|r| rect_contains(r, x, y))
                    .unwrap_or(false)
                    || self
                        .details_copy_hit
                        .map(|r| rect_contains(r, x, y))
                        .unwrap_or(false);
                let cur = if hand {
                    windows::Win32::UI::WindowsAndMessaging::IDC_HAND
                } else {
                    windows::Win32::UI::WindowsAndMessaging::IDC_ARROW
                };
                unsafe {
                    if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, cur) {
                        SetCursor(Some(h));
                    }
                }
                return;
            }
        }
        if self.film_visible() {
            let (_, ch) = self.client();
            let near = y >= ch - 64.0 * self.dpi && self.drag.is_none();
            if near != self.film.near {
                self.film.near = near;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            if near && self.drag.is_none() {
                let hand = self.film_slot_at(x, y).is_some();
                let cur = if hand {
                    windows::Win32::UI::WindowsAndMessaging::IDC_HAND
                } else {
                    windows::Win32::UI::WindowsAndMessaging::IDC_ARROW
                };
                unsafe {
                    if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, cur) {
                        SetCursor(Some(h));
                    }
                }
                return;
            }
        } else if self.film.near {
            self.film.near = false;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        if self.pinned_hidden {
            let dx = x - self.pin_anchor.0;
            let dy = y - self.pin_anchor.1;
            if dx * dx + dy * dy > 36.0 {
                self.pinned_hidden = false;
            }
        }
        let hover = self.hit_button(x, y);
        if hover != self.hover_button {
            self.hover_button = hover;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        unsafe {
            let (vw, vh) = self.content();
            let (ix, iy, iw, ih) =
                self.view
                    .image_rect(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
            let inside = (x as f64) >= ix
                && (x as f64) <= ix + iw
                && (y as f64) >= iy
                && (y as f64) <= iy + ih;
            let cursor = if hover.is_some() || inside {
                windows::Win32::UI::WindowsAndMessaging::IDC_HAND
            } else {
                windows::Win32::UI::WindowsAndMessaging::IDC_ARROW
            };
            if let Ok(h) = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(None, cursor) {
                SetCursor(Some(h));
            }
        }
        if self.overlay_alpha < 0.99 {
            self.overlay_alpha = 1.0;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }

        if let Some(drag) = &mut self.drag {
            let dx = (x - drag.start.0) as f64;
            let dy = (y - drag.start.1) as f64;
            if dx.abs() > 2.0 || dy.abs() > 2.0 {
                drag.moved = true;
            }
            let now = Instant::now();
            let sdt = now.duration_since(drag.last_t).as_secs_f64();
            if drag.moved {
                let sdx = (x - drag.last_x) as f64;
                let sdy = (y - drag.last_y) as f64;
                if sdt > 0.005 && sdt < 0.12 {
                    let nvx = sdx / sdt;
                    let nvy = sdy / sdt;
                    drag.vx = drag.vx * 0.35 + nvx * 0.65;
                    drag.vy = drag.vy * 0.35 + nvy * 0.65;
                } else if sdt >= 0.12 {
                    drag.vx = 0.0;
                    drag.vy = 0.0;
                }
            }
            drag.last_x = x;
            drag.last_y = y;
            drag.last_t = now;
            if self.pano_active {
                self.pano_yaw = (drag.cx as f32 - dx as f32 * 0.004)
                    .rem_euclid(std::f32::consts::TAU);
                self.pano_pitch = (drag.cy as f32 + dy as f32 * 0.004).clamp(-1.45, 1.45);
            } else {
                let zoom = self.view.zoom;
                self.view.cx = drag.cx - dx / zoom;
                self.view.cy = drag.cy - dy / zoom;
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    fn hit_button(&self, x: f32, y: f32) -> Option<u8> {
        let layout = self.layout();
        if x < layout.capsule.left
            || x > layout.capsule.right
            || y < layout.capsule.top
            || y > layout.capsule.bottom
        {
            return None;
        }
        let slot =
            ((x - layout.capsule.left - CAPSULE_PAD * self.dpi) / (26.0 * self.dpi)).floor() as i32;
        if slot < 0 {
            return None;
        }
        self.capsule_buttons().get(slot as usize).copied()
    }

    fn hit_arrow(&self, x: f32, y: f32) -> Option<isize> {
        if self.folder.len() < 2 {
            return None;
        }
        let layout = self.layout();
        let d = (x - layout.left_arrow.0).powi(2) + (y - layout.left_arrow.1).powi(2);
        if d <= layout.arrow_r.powi(2) && self.index > 0 {
            return Some(-1);
        }
        let d = (x - layout.right_arrow.0).powi(2) + (y - layout.right_arrow.1).powi(2);
        if d <= layout.arrow_r.powi(2) && self.index + 1 < self.folder.len() {
            return Some(1);
        }
        None
    }

    fn in_title_strip(&self, x: f32, y: f32) -> bool {
        if self.mode != Mode::Window {
            return false;
        }
        // 用窗口客户区宽度，而不是图片区：详情面板顶部也要能拖动窗口
        let (cw, _) = self.client();
        let d = self.dpi;
        y >= 0.0 && y < TITLE_H * d && x > 8.0 * d && x < cw - 8.0 * d
    }

    /// 清理上一次按键遗留的瞬态。焦点切到新弹出的设置窗口时鼠标抬起会发给
    /// 设置窗口，主窗口收不到 WM_LBUTTONUP，残留的 swallow/title_drag/capture
    /// 会吞掉下一次点击。新的按下总是从干净状态开始。
    fn reset_pointer_state(&mut self) {
        let had_capture = self.title_drag.take().is_some() || self.drag.take().is_some();
        if had_capture {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.pending_click = None;
        self.pressed_button = None;
        self.modal_click_swallow = false;
        self.pending_native_move = None;
        self.pan_vel_x = 0.0;
        self.pan_vel_y = 0.0;
    }

    fn on_lbutton_down(&mut self, x: f32, y: f32) {
        self.last_input = Instant::now();
        self.stop_inertia();
        self.reset_pointer_state();
        if self.loupe_active && self.loupe_pinned && !self.pano_active {
            // Shift 还按着：连续点击重新钉到新位置；松开 Shift 后的下一次点击才收起。
            if self.loupe_shift_held {
                if self.loupe_contains(x, y) {
                    self.set_loupe_point(x, y);
                }
            } else {
                self.dismiss_loupe();
            }
            self.modal_click_swallow = true;
            return;
        }
        if self.pano_active {
            self.pano_auto = false;
        }
        if self.about_open {
            self.about_click(x, y);
            self.modal_click_swallow = true;
            return;
        }
        if self.menu_open {
            self.menu_click(x, y);
            self.modal_click_swallow = true;
            return;
        }
        if self.help_open {
            self.help_open = false;
            self.modal_click_swallow = true;
            self.invalidate();
            return;
        }
        let store_id = self
            .codec_buttons
            .iter()
            .find(|(r, _)| rect_contains(*r, x, y))
            .map(|(_, id)| *id);
        if let Some(id) = store_id {
            self.open_store(id);
            self.modal_click_swallow = true;
            return;
        }
        // 标题条优先于详情面板：窗口模式下顶部整条都能拖动窗口
        if self.in_title_strip(x, y) && self.hit_button(x, y).is_none() {
            crate::log::line(&format!("title drag start {x:.0},{y:.0}"));
            self.title_drag = Some((x, y));
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
            return;
        }
        if self.details_open {
            let (cw, _) = self.client();
            if x >= cw - self.details_width_for(cw) && self.hit_button(x, y).is_none() {
                if let Some(hit) = self.details_copy_hit {
                    if rect_contains(hit, x, y) {
                        self.copy_details();
                        self.modal_click_swallow = true;
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                        }
                        return;
                    }
                }
                if let Some(hit) = self.details_gps_hit {
                    if rect_contains(hit, x, y) {
                        self.details_show_gps = !self.details_show_gps;
                        self.details_gps_hit = None;
                        self.modal_click_swallow = true;
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                        }
                        return;
                    }
                }
                self.modal_click_swallow = true;
                return;
            }
        }
        if self.film_visible() && self.film.reveal > 0.5 && rect_contains(self.film.bar, x, y) {
            if let Some(i) = self.film_slot_at(x, y) {
                self.open_index(i);
            }
            return;
        }
        if let Some(b) = self.hit_button(x, y) {
            self.pressed_button = Some(b);
            return;
        }
        // 左右翻页按钮可能落在图片外；必须先于“点空白切窗口”处理
        if self.hit_arrow(x, y).is_some() {
            return;
        }
        if self.loupe_active && !self.pano_active {
            if self.loupe_contains(x, y) {
                self.set_loupe_point(x, y);
            } else {
                self.set_loupe_active(false);
            }
            // Shift 按住期间的点击只用于定位，不能误触全屏/窗口切换。
            self.modal_click_swallow = true;
            return;
        }
        // 标题条：先自己接管，拖动超过 4px 再交还给系统做原生移动
        if self.in_title_strip(x, y) {
            self.title_drag = Some((x, y));
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }
        if self.pano_active {
            self.pending_click = Some((x, y, Instant::now()));
            self.drag = Some(Drag {
                start: (x, y),
                cx: self.pano_yaw as f64,
                cy: self.pano_pitch as f64,
                moved: false,
                last_x: x,
                last_y: y,
                last_t: Instant::now(),
                vx: 0.0,
                vy: 0.0,
            });
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }
        // 点在图片上：放大后开始平移
        let (vw, vh) = self.content();
        let (ix, iy, iw, ih) =
            self.view
                .image_rect(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        let inside =
            (x as f64) >= ix && (x as f64) <= ix + iw && (y as f64) >= iy && (y as f64) <= iy + ih;
        if inside {
            // 点击/拖动立即接管动画，避免 tick 继续改写画面。
            self.zoom_anim = None;
            self.zoom_target = self.view.zoom;
            self.pending_click = Some((x, y, Instant::now()));
            // 小图也能拖：把图从屏幕边缘拉回来，或者移到任意位置。
            self.drag = Some(Drag {
                start: (x, y),
                cx: self.view.cx,
                cy: self.view.cy,
                moved: false,
                last_x: x,
                last_y: y,
                last_t: Instant::now(),
                vx: 0.0,
                vy: 0.0,
            });
            unsafe {
                SetCapture(self.hwnd);
            }
        } else if !inside && self.mode == Mode::Fullscreen {
            // 全屏下点空白：切窗口
            self.toggle_mode();
        }
    }

    fn on_lbutton_up(&mut self, x: f32, y: f32) {
        // 图片拖动可能结束在详情面板/缩略图条上：先统一收尾，
        // 否则提前 return 会把 capture 和拖动态留在原地。
        let dragged = self.drag.as_ref().map(|d| d.moved).unwrap_or(false);
        let drag_start = self.drag.as_ref().map(|d| d.start);
        let drag_vel = self.drag.as_ref().map(|d| (d.vx, d.vy, d.last_t));
        if self.drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            if dragged && !self.pano_active && self.animations {
                if let Some((vx, vy, lt)) = drag_vel {
                    if lt.elapsed() < Duration::from_millis(70) {
                        let speed = (vx * vx + vy * vy).sqrt();
                        if speed > 120.0 {
                            let cap = 900.0_f64;
                            let k = if speed > cap { cap / speed } else { 1.0 };
                            let zoom = self.view.zoom.max(0.01);
                            self.pan_vel_x = -vx * k / zoom;
                            self.pan_vel_y = -vy * k / zoom;
                        }
                    }
                }
            }
            if std::env::var_os("MICASA_ANIMLOG").is_some() {
                let (sx, sy) = drag_start.unwrap_or((0.0, 0.0));
                log::line(&format!(
                    "drag end start=({sx:.0},{sy:.0}) end=({x:.0},{y:.0}) cx={:.1} cy={:.1} zoom={:.4}",
                    self.view.cx, self.view.cy, self.view.zoom
                ));
            }
            if dragged {
                self.pending_click = None;
                return;
            }
        }
        if self.modal_click_swallow {
            self.modal_click_swallow = false;
            return;
        }
        if self.details_open && self.title_drag.is_none() {
            let (cw, _) = self.client();
            if x >= cw - self.details_width_for(cw) && self.hit_button(x, y).is_none() {
                return;
            }
        }
        if self.film_visible() && self.film.reveal > 0.5 && rect_contains(self.film.bar, x, y) {
            return;
        }
        if self.title_drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            let now = Instant::now();
            if let Some((t, px, py)) = self.last_title_click {
                if now.duration_since(t) < Duration::from_millis(420)
                    && (x - px).abs() < 6.0
                    && (y - py).abs() < 6.0
                {
                    self.last_title_click = None;
                    log::line("title double-click -> fullscreen");
                    self.toggle_mode();
                    return;
                }
            }
            self.last_title_click = Some((now, x, y));
            return;
        }
        if let Some((cx, cy, _)) = self.pending_click.take() {
            let moved = (x - cx).abs() > 3.0 || (y - cy).abs() > 3.0;
            if !moved && !dragged {
                // 点图片：切换悬浮层的显示
                self.pinned_hidden = !self.pinned_hidden;
                self.pin_anchor = (x, y);
                self.last_input = Instant::now();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
        if let Some(delta) = self.hit_arrow(x, y) {
            self.navigate(delta);
            return;
        }
        if let Some(b) = self.pressed_button.take() {
            if self.hit_button(x, y) == Some(b) {
                match b {
                    0 => self.toggle_mode(),
                    1 => self.rotate(false),
                    2 => self.rotate(true),
                    3 => self.toggle_details(),
                    4 => {
                        self.menu_open = !self.menu_open;
                        self.about_open = false;
                        self.last_input = Instant::now();
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                        }
                    }
                    5 => self.begin_close(),
                    6 => self.print_current(),
                    7 => self.toggle_topmost_pin(),
                    _ => {}
                }
            }
            return;
        }
        self.drag = None;
    }

    fn on_double_click(&mut self, x: f32, y: f32) {
        if self.help_open {
            return;
        }
        if self.loupe_active && !self.pano_active {
            if self.loupe_pinned && !self.loupe_shift_held {
                self.dismiss_loupe();
            } else if self.loupe_contains(x, y) {
                self.set_loupe_point(x, y);
            }
            self.modal_click_swallow = true;
            return;
        }
        if self.details_open && self.title_drag.is_none() {
            let (cw, _) = self.client();
            if x >= cw - self.details_width_for(cw) && self.hit_button(x, y).is_none() {
                return;
            }
        }
        if self.film_visible() && rect_contains(self.film.bar, x, y) {
            return;
        }
        if self.hit_button(x, y).is_some() {
            return;
        }
        // 标题条：系统已经把第二次按下识别成 DBLCLK，直接切全屏
        if self.in_title_strip(x, y) {
            self.last_title_click = None;
            log::line("title dblclk -> fullscreen");
            self.toggle_mode();
            return;
        }
        if self.pano_active {
            let default = 75.0_f32.to_radians();
            let zoomed = 35.0_f32.to_radians();
            self.pano_fov_target = if (self.pano_fov_target - default).abs() < 0.01 {
                zoomed
            } else {
                default
            };
            self.last_input = Instant::now();
            self.invalidate();
            return;
        }
        // 基点可能是智能缩放，不一定是 fit；双击在“基点”和 100% 之间切换。
        let base = self.base_zoom();
        let target_is_base = (self.zoom_target - base).abs() < 1e-4;
        if target_is_base {
            // fit -> 100%：继续围绕鼠标位置放大。
            self.animate_to_zoom(1.0, Some((x as f64, y as f64)));
        } else {
            // 100% -> fit/base：以双击点为起点锚点，Hermite 回到 fit 中央。
            self.animate_return_to_fit(x as f64, y as f64, base);
        }
        self.show_zoom_hint();
    }

    fn on_wheel(&mut self, screen: (i32, i32), delta: f32, ctrl: bool) {
        self.last_input = Instant::now();
        let mut pt = POINT {
            x: screen.0,
            y: screen.1,
        };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut pt);
        }
        if self.details_open {
            let (cw, _) = self.client();
            if (pt.x as f32) >= cw - self.details_width_for(cw) {
                self.details_scroll = (self.details_scroll - delta * 70.0 * self.dpi)
                    .clamp(0.0, self.details_max_scroll);
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                return;
            }
        }
        if self.film_visible()
            && self.film.reveal > 0.5
            && rect_contains(self.film.bar, pt.x as f32, pt.y as f32)
        {
            let (cw, ch) = self.content();
            let (_bar, al, ar, sw, _sh) = self.film_metrics(cw, ch);
            let view = (ar - al).max(1.0);
            let content = self.folder.len() as f32 * sw;
            let max_scroll = (content - view).max(0.0);
            self.film.target = (self.film.target - delta * 140.0 * self.dpi).clamp(0.0, max_scroll);
            self.film.near = true;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            return;
        }
        if self.pano_active {
            self.pano_auto = false;
            self.pano_fov = (self.pano_fov - delta * 0.06).clamp(0.35, 1.6);
            self.pano_fov_target = self.pano_fov;
            self.invalidate();
            return;
        }
        if self.loupe_active {
            // 放大镜固定 100%，滚轮不改变倍率，也不误缩放主图。
            self.invalidate();
            return;
        }
        self.stop_inertia();
        if self.settings.wheel == WheelMode::Page && !ctrl {
            self.navigate(if delta > 0.0 { -1 } else { 1 });
            return;
        }
        let (vw, vh) = self.content();
        let fit = View::fit_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        let factor = 1.1_f64.powf(delta as f64);
        self.zoom_anim = None;
        self.zoom_target = (self.zoom_target * factor).clamp(min_zoom(fit), max_zoom(fit));
        self.zoom_anchor = (pt.x as f64, pt.y as f64);
        self.show_zoom_hint();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
}

fn rect_contains(
    r: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    x: f32,
    y: f32,
) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn sample_pixels(pixels: &[u8]) -> Vec<u8> {
    let n = pixels.len() / 4;
    if n == 0 {
        return Vec::new();
    }
    let max = 65_536usize;
    if n <= max {
        return pixels.to_vec();
    }
    let step = n.div_ceil(max);
    let mut out = Vec::with_capacity(max * 4);
    let mut i = 0usize;
    while i < n && out.len() < max * 4 {
        let o = i * 4;
        out.extend_from_slice(&pixels[o..o + 4]);
        i += step;
    }
    out
}

/// 3 个 256 桶：R / G / B。透明像素跳过。
fn histogram(pixels: &[u8]) -> Vec<u32> {
    let mut h = vec![0u32; 768];
    for p in pixels.as_chunks::<4>().0 {
        if p[3] < 16 {
            continue;
        }
        h[p[2] as usize] += 1;
        h[256 + p[1] as usize] += 1;
        h[512 + p[0] as usize] += 1;
    }
    h
}

fn shell_open(uri: &str) -> bool {
    let wide: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    (r.0 as isize) > 32
}

fn wrap_detail_value(r: &mut Renderer, text: &str, max_width: f32, size: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for ch in text.chars() {
        let mut candidate = line.clone();
        candidate.push(ch);
        if !line.is_empty() && r.measure(&candidate, size) > max_width {
            lines.push(line);
            line = ch.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn hist_pixels(hist: &[u32]) -> Vec<u8> {
    let mut max = 1u32;
    for v in hist.iter() {
        max = max.max(*v);
    }
    let mut heights = [0f32; 3];
    let mut buf = vec![0u8; 256 * 128 * 4];
    for y in 0..128 {
        for x in 0..256 {
            let i = (y * 256 + x) * 4;
            buf[i] = 28;
            buf[i + 1] = 28;
            buf[i + 2] = 24;
            buf[i + 3] = 255;
        }
    }
    let colors = [
        (255.0, 76.0, 76.0),
        (72.0, 205.0, 100.0),
        (80.0, 132.0, 255.0),
    ];
    for x in 0..256 {
        for c in 0..3 {
            let v = hist[c * 256 + x] as f32 / max as f32;
            heights[c] = v.sqrt() * 126.0;
        }
        for y in 0..128 {
            let mut br = 0.0f32;
            let mut bg = 0.0f32;
            let mut bb = 0.0f32;
            for c in 0..3 {
                let h = heights[c];
                if h > 0.0 && y as f32 >= 126.0 - h {
                    br += colors[c].0 * 0.45;
                    bg += colors[c].1 * 0.45;
                    bb += colors[c].2 * 0.45;
                }
            }
            if br + bg + bb <= 0.0 {
                continue;
            }
            let i = (y * 256 + x) * 4;
            let (r0, g0, b0) = (buf[i + 2] as f32, buf[i + 1] as f32, buf[i] as f32);
            buf[i] = (b0 * 0.55 + bb).min(255.0) as u8;
            buf[i + 1] = (g0 * 0.55 + bg).min(255.0) as u8;
            buf[i + 2] = (r0 * 0.55 + br).min(255.0) as u8;
            buf[i + 3] = 255;
        }
    }
    buf
}

fn min_zoom(fit: f64) -> f64 {
    (fit * 0.5).min(1.0)
}

fn max_zoom(fit: f64) -> f64 {
    // 正常图保持 8×fit；超大图至少允许到 150%，否则 fit 很小时滚轮上不去。
    (fit * 8.0).max(1.5)
}

fn draw_alpha_bg(
    r: &mut Renderer,
    bg: AlphaBg,
    dst: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    opacity: f32,
) {
    match bg {
        AlphaBg::None => {}
        AlphaBg::CheckerLight => r.fill_checker(dst, false, opacity),
        AlphaBg::CheckerDark => r.fill_checker(dst, true, opacity),
        AlphaBg::Black => r.fill(dst, Color::rgba(0, 0, 0, opacity)),
        AlphaBg::White => r.fill(dst, Color::rgba(255, 255, 255, opacity)),
    }
}

struct Layout {
    title_h: f32,
    capsule: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    left_arrow: (f32, f32),
    right_arrow: (f32, f32),
    arrow_r: f32,
}

/// 独立设置窗口的消息分发。
pub fn dispatch_settings(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_CLOSE => {
            with_app(|app| app.hide_settings_window());
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PAINT => {
            with_app(|app| app.draw_settings_window());
            unsafe {
                let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                let _ = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
            }
            Some(LRESULT(0))
        }
        WM_NCHITTEST => {
            let sx = loword(lparam) as i16 as i32;
            let sy = hiword(lparam) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            }
            let dpi = crate::window::dpi(hwnd);
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
            }
            let cw = (rc.right - rc.left) as f32;
            let x = pt.x as f32;
            let y = pt.y as f32;
            let in_close = x >= cw - 46.0 * dpi && y >= 8.0 * dpi && y <= 42.0 * dpi;
            if y >= 0.0 && y < 54.0 * dpi && !in_close {
                return Some(LRESULT(HTCAPTION as isize));
            }
            Some(LRESULT(HTCLIENT as isize))
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            with_app(|app| app.settings_mouse_move(x, y));
            Some(LRESULT(0))
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            unsafe {
                let _ = SetCapture(hwnd);
            }
            with_app(|app| app.settings_lbutton_down(x, y));
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            with_app(|app| app.settings_lbutton_up());
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let screen = (loword(lparam) as i16 as i32, hiword(lparam) as i16 as i32);
            with_app(|app| app.settings_wheel(screen, delta));
            Some(LRESULT(0))
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            with_app(|app| app.settings_key(vk));
            Some(LRESULT(0))
        }
        WM_KEYUP => Some(LRESULT(0)),
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) != 0 {
                with_app(|app| app.refresh_codec_support());
            }
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            let rc = unsafe { *(lparam.0 as *const RECT) };
            with_app(|app| {
                if let Some(r) = app.settings_renderer.as_mut() {
                    let _ = r.resize((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
                }
                app.invalidate_settings();
            });
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rc.left,
                    rc.top,
                    rc.right - rc.left,
                    rc.bottom - rc.top,
                    SWP_NOACTIVATE,
                );
            }
            Some(LRESULT(0))
        }
        WM_SIZE => {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
            }
            with_app(|app| {
                if let Some(r) = app.settings_renderer.as_mut() {
                    let _ = r.resize((rc.right - rc.left).max(1) as u32, (rc.bottom - rc.top).max(1) as u32);
                }
                app.invalidate_settings();
            });
            Some(LRESULT(0))
        }
        _ => None,
    }
}

pub fn dispatch(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_CLOSE => {
            let handled = with_app(|app| app.begin_close()).is_some();
            if !handled {
                crate::window::close(hwnd);
                unsafe {
                    PostQuitMessage(0);
                }
                crate::hard_exit(0);
            }
            Some(LRESULT(0))
        }
        WM_PAINT => {
            with_app(|app| app.draw());
            unsafe {
                let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                let _ = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
            }
            Some(LRESULT(0))
        }
        WM_SIZE => {
            let minimized = wparam.0 == 1; // SIZE_MINIMIZED
            with_app(|app| {
                if minimized {
                    if !app.inactive_reclaimed {
                        app.inactive_reclaimed = true;
                        app.shrink_caches(true, "minimized");
                    }
                    return;
                }
                app.inactive_reclaimed = false;
                app.ensure_fast_tick();
                let (w, h) = app.client();
                let _ = app.renderer.resize(w as u32, h as u32);
                app.film.center_pending = true;
                app.schedule_glass_refresh(Duration::from_millis(80));
                if app.pano_active && !app.pano_ready {
                    if let Some(f) = app.frame.as_ref() {
                        if !f.pixels.is_empty() {
                            app.pano_next_use_base();
                        }
                    }
                    if !app.pano_ready {
                        let req = app.path.clone();
                        let gen = app.pano_gen;
                        let page = app.page;
                        let dec = app.pano_decoder.get_or_insert_with(|| Decoder::spawn(app.hwnd));
                        dec.request(req, gen, 4096, page);
                    }
                }
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            });
            Some(LRESULT(0))
        }
        WM_ENTERSIZEMOVE => {
            with_app(|app| app.begin_window_drag());
            Some(LRESULT(0))
        }
        WM_EXITSIZEMOVE => {
            with_app(|app| {
                app.remember_window_now();
                app.end_window_drag();
            });
            Some(LRESULT(0))
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) != 0;
            with_app(|app| app.set_active(active));
            Some(LRESULT(0))
        }
        WM_SETTINGCHANGE => {
            with_app(|app| app.refresh_acrylic_look());
            Some(LRESULT(0))
        }
        // WM_POWERBROADCAST: 电源/会话恢复时刷新外观并唤醒定时器
        0x0218 => {
            with_app(|app| {
                app.refresh_acrylic_look();
                app.invalidate();
            });
            Some(LRESULT(1))
        }
        WM_TIMER if wparam.0 == TIMER_TICK => {
            with_app(|app| app.tick());
            None
        }
        WM_THUMB_READY => {
            with_app(|app| {
                let mut incoming = Vec::new();
                if let Some(tw) = app.thumb_worker.as_ref() {
                    while let Ok(t) = tw.events.try_recv() {
                        incoming.push(t);
                    }
                }
                for t in incoming {
                    let loading = matches!(app.thumbs.get(&t.path), Some(ThumbState::Loading));
                    if !loading {
                        continue;
                    }
                    if t.width == 0 || t.height == 0 {
                        app.thumbs.insert(t.path, ThumbState::Failed);
                        continue;
                    }
                    match app.renderer.upload(t.width, t.height, &t.pixels) {
                        Ok(bmp) => {
                            app.thumbs.insert(
                                t.path,
                                ThumbState::Ready {
                                    bmp,
                                    w: t.width,
                                    h: t.height,
                                },
                            );
                        }
                        Err(_) => {
                            app.thumbs.insert(t.path, ThumbState::Failed);
                        }
                    }
                    app.trim_thumbs();
                }
                unsafe {
                    let _ = InvalidateRect(Some(app.hwnd), None, false);
                }
            });
            Some(LRESULT(0))
        }
        WM_SCAN_READY => {
            with_app(|app| {
                let mut latest = None;
                if let Some(scanner) = app.scanner.as_ref() {
                    while let Ok(res) = scanner.events.try_recv() {
                        if res.gen == app.scan_gen {
                            latest = Some(res);
                        }
                    }
                }
                if let Some(res) = latest {
                    app.apply_scan(res);
                }
            });
            Some(LRESULT(0))
        }
        crate::print::WM_PRINT_DONE => {
            with_app(|app| {
                if let Some(msg) = crate::print::take_status() {
                    app.print_status = Some((msg, Instant::now()));
                    app.invalidate();
                }
            });
            Some(LRESULT(0))
        }
        WM_FRAME_READY => {
            with_app(|app| {
                while let Ok(ev) = app.decoder.events.try_recv() {
                    match ev {
                        Event::Frame(frame) => app.apply_frame(frame),
                        Event::AnimFrame {
                            gen,
                            cycle,
                            index,
                            width,
                            height,
                            delay,
                            has_alpha,
                            pixels,
                        } => app.apply_anim_frame(
                            gen, cycle, index, width, height, delay, has_alpha, pixels,
                        ),
                        Event::CropFailed { gen, message } => {
                            crate::log::line(&format!("crop failed gen={gen}: {message}"));
                            if gen == app.gen {
                                app.crop_pending = false;
                                app.crop_failed = true;
                                app.load_mark = LoadMark::Failed;
                                app.invalidate();
                            }
                        }
                        Event::CacheSample {
                            class,
                            elapsed_ms,
                            pixels,
                        } => {
                            let changed =
                                app.settings.observe_cache_sample(class, elapsed_ms, pixels);
                            if changed {
                                app.settings.save();
                                let cp = app.settings.cache_policy();
                                app.decoder.set_cache_policy(cp);
                                app.tile_ring.set_cache_policy(cp);
                            }
                            crate::log::line(&format!(
                                "cache sample class={class:?} {}ms {}mp changed={changed}",
                                elapsed_ms,
                                pixels / 1_000_000
                            ));
                        }
                        Event::Error { gen, message } => {
                            crate::log::line(&format!("decode error gen={gen}: {message}"));
                            if gen == app.gen {
                                if let Some(prompt) = codec_prompt_for(&app.path, &message) {
                                    app.codec_prompt = Some(prompt);
                                    app.error = Some(prompt.title.0.into());
                                    log::line(&format!("codec prompt: {}", prompt.title.0));
                                } else {
                                    app.error = Some(message);
                                }
                                app.load_mark = LoadMark::Failed;
                                unsafe {
                                    let _ = InvalidateRect(Some(app.hwnd), None, false);
                                }
                            }
                        }
                    }
                }
                app.poll_tile_ring();
                let mut levs = Vec::new();
                if let Some(d) = app.loupe_decoder.as_ref() {
                    while let Ok(ev) = d.events.try_recv() {
                        levs.push(ev);
                    }
                }
                for ev in levs {
                    match ev {
                        Event::Frame(frame) => app.apply_loupe_frame(frame),
                        Event::CropFailed { gen, message } => {
                            log::line(&format!("loupe crop failed gen={gen}: {message}"));
                        }
                        Event::CacheSample { .. } | Event::AnimFrame { .. } => {}
                        Event::Error { gen, message } => {
                            log::line(&format!("loupe decode error gen={gen}: {message}"));
                        }
                    }
                }
                let mut pevs = Vec::new();
                if let Some(d) = app.pano_decoder.as_ref() {
                    while let Ok(ev) = d.events.try_recv() {
                        pevs.push(ev);
                    }
                }
                for ev in pevs {
                    match ev {
                        Event::Frame(frame) => app.apply_pano_frame(frame),
                        Event::CropFailed { .. } => {}
                        Event::CacheSample { .. } | Event::AnimFrame { .. } => {}
                        Event::Error { gen, message } => {
                            log::line(&format!("pano decode error gen={gen}: {message}"));
                        }
                    }
                }
                // 缓存 builder 等后台完成也通过 WM_FRAME_READY 唤醒，触发下一轮 tick/重绘。
                app.invalidate();
            });
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let pending = with_app(|app| {
                app.pointer_moves = app.pointer_moves.saturating_add(1);
                app.on_mouse_move(x, y);
                app.pending_native_move.take()
            })
            .flatten();
            if let Some(pt) = pending {
                let lp = ((pt.y as isize) << 16) | (pt.x as isize & 0xFFFF);
                unsafe {
                    let _ = SendMessageW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(lp)),
                    );
                }
            }
            None
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            with_app(|app| app.on_lbutton_down(x, y));
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            with_app(|app| app.on_lbutton_up(x, y));
            Some(LRESULT(0))
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = mouse_xy(lparam);
            with_app(|app| app.on_double_click(x, y));
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let ctrl = (wparam.0 & 0x0008) != 0;
            let screen = (loword(lparam) as i16 as i32, hiword(lparam) as i16 as i32);
            with_app(|app| app.on_wheel(screen, delta, ctrl));
            Some(LRESULT(0))
        }
        WM_KEYDOWN => {
            let repeat = (lparam.0 as u32 >> 30) & 1 != 0;
            with_app(|app| on_key(app, wparam.0 as u16, repeat));
            Some(LRESULT(0))
        }
        WM_KEYUP => {
            let vk = wparam.0 as u16;
            with_app(|app| {
                if vk == VK_LEFT.0 {
                    app.release_nav(-1);
                } else if vk == VK_RIGHT.0 {
                    app.release_nav(1);
                } else if vk == 0x10 || vk == 0xA0 || vk == 0xA1 {
                    app.loupe_shift_held = false;
                    app.set_loupe_active(false);
                }
            });
            Some(LRESULT(0))
        }
        WM_KILLFOCUS => {
            with_app(|app| {
                app.stop_nav_hold();
                app.loupe_shift_held = false;
                app.set_loupe_active(false);
                app.reset_pointer_state();
            });
            None
        }
        WM_COPYDATA => {
            let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            crate::log::line(&format!("copy_data cb={} dw={}", cds.cbData, cds.dwData));
            if cds.cbData >= 2 && !cds.lpData.is_null() {
                let len = (cds.cbData as usize / 2).saturating_sub(1);
                let wide = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, len) };
                let text = String::from_utf16_lossy(wide);
                crate::log::line(&format!("copy_data path={text}"));
                let path = PathBuf::from(text);
                with_app(|app| {
                    app.open_path(path);
                    unsafe {
                        let _ =
                            windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(app.hwnd);
                    }
                });
            }
            Some(LRESULT(1))
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut core::ffi::c_void);
            unsafe {
                let count = DragQueryFileW(hdrop, u32::MAX, None);
                if count > 0 {
                    // 多文件拖入明确只打开第一个；逐个查询长度并动态分配，避免固定缓冲越界。
                    let mut first: Option<PathBuf> = None;
                    for i in 0..count {
                        let need = DragQueryFileW(hdrop, i, None) as usize;
                        if need == 0 {
                            continue;
                        }
                        let mut buf = vec![0u16; need + 1];
                        let n = DragQueryFileW(hdrop, i, Some(&mut buf));
                        if n > 0 {
                            let take = (n as usize).min(need);
                            let path = PathBuf::from(String::from_utf16_lossy(&buf[..take]));
                            if first.is_none() {
                                first = Some(path);
                            }
                        }
                    }
                    if let Some(path) = first {
                        with_app(|app| app.open_path(path));
                    }
                }
                DragFinish(hdrop);
            }
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32 / 96.0;
            let rc = unsafe { *(lparam.0 as *const RECT) };
            with_app(|app| {
                app.dpi = new_dpi;
                let _ = app
                    .renderer
                    .resize((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32);
                app.schedule_glass_refresh(Duration::from_millis(80));
            });
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rc.left,
                    rc.top,
                    rc.right - rc.left,
                    rc.bottom - rc.top,
                    SWP_NOACTIVATE,
                );
            }
            Some(LRESULT(0))
        }
        WM_NCHITTEST => {
            let sx = loword(lparam) as i16 as i32;
            let sy = hiword(lparam) as i16 as i32;
            with_app(|app| {
                if app.mode == Mode::Fullscreen {
                    return Some(LRESULT(HTCLIENT as isize));
                }

                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                }
                let (cw, ch) = app.client();
                let b = (6.0 * app.dpi).max(4.0);
                let (x, y) = (pt.x as f32, pt.y as f32);

                if app.hit_button(x, y).is_some() {
                    return Some(LRESULT(HTCLIENT as isize));
                }

                let (l, r, t, bo) = (x < b, x > cw - b, y < b, y > ch - b);
                let edge = match (l, r, t, bo) {
                    (true, _, true, _) => Some(HTTOPLEFT),
                    (true, _, _, true) => Some(HTBOTTOMLEFT),
                    (_, true, true, _) => Some(HTTOPRIGHT),
                    (_, true, _, true) => Some(HTBOTTOMRIGHT),
                    (true, _, _, _) => Some(HTLEFT),
                    (_, true, _, _) => Some(HTRIGHT),
                    (_, _, true, _) => Some(HTTOP),
                    (_, _, _, true) => Some(HTBOTTOM),
                    _ => None,
                };
                if let Some(ht) = edge {
                    return Some(LRESULT(ht as isize));
                }

                // 标题条也返回 HTCLIENT：交给系统 HTCAPTION 会让它进入
                // 原生拖拽循环，双击消息被吞掉，系统就自己最大化了。
                let _ = (cw, x, y);
                Some(LRESULT(HTCLIENT as isize))
            })
            .flatten()
        }
        _ => None,
    }
}

fn on_key(app: &mut App, vk: u16, repeat: bool) {
    app.last_input = Instant::now();
    if vk == 0x71 {
        app.toggle_glass_debug();
        return;
    }
    if vk == VK_ESCAPE.0 && app.settings_ui.open {
        app.hide_settings_window();
        return;
    }
    if app.about_open {
        if vk == VK_ESCAPE.0 {
            app.about_open = false;
            unsafe {
                let _ = InvalidateRect(Some(app.hwnd), None, false);
            }
        }
        return;
    }
    if app.menu_open {
        if vk == VK_ESCAPE.0 {
            app.menu_open = false;
            unsafe {
                let _ = InvalidateRect(Some(app.hwnd), None, false);
            }
        }
        return;
    }
    if app.help_open {
        if vk == VK_ESCAPE.0 || vk == VK_F1.0 {
            app.help_open = false;
            app.invalidate();
        }
        return;
    }
    if vk == VK_F1.0 {
        app.help_open = true;
        app.last_input = Instant::now();
        app.invalidate();
        return;
    }
    // Shift 按住显示放大镜，松开隐藏；位置只由点击决定。
    if vk == 0x10 || vk == 0xA0 || vk == 0xA1 {
        if !repeat {
            app.loupe_shift_held = true;
            app.set_loupe_active(true);
        }
        return;
    }
    if vk == 0x50 {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0
            || (unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000) != 0;
        if ctrl {
            app.print_current();
            return;
        }
        if app.pano_available || app.pano_active {
            app.toggle_panorama();
            return;
        }
    }
    if vk == 0x49 {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0
            || (unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000) != 0;
        if ctrl {
            app.inverted = !app.inverted;
            app.invalidate();
            return;
        }
        app.toggle_details();
        return;
    }
    if vk == VK_ESCAPE.0 && app.pano_active {
        app.toggle_panorama();
        return;
    }
    if vk == VK_ESCAPE.0 && app.codec_prompt.is_some() {
        app.begin_close();
        return;
    }
    if vk == VK_ESCAPE.0 && app.loupe_active {
        app.dismiss_loupe();
        return;
    }
    if vk == VK_ESCAPE.0 && app.details_open {
        app.set_details(false);
        return;
    }
    match vk {
        v if v == VK_ESCAPE.0 => app.begin_close(),
        v if v == VK_LEFT.0 => {
            if !repeat {
                app.press_nav(-1);
            }
        }
        v if v == VK_RIGHT.0 => {
            if !repeat {
                app.press_nav(1);
            }
        }
        v if v == VK_UP.0 => app.zoom_step(1.1),
        v if v == VK_DOWN.0 => app.zoom_step(1.0 / 1.1),
        v if v == VK_F11.0 => app.toggle_mode(),
        v if v == VK_OEM_PLUS.0 || v == VK_ADD.0 => {
            if app.pano_active {
                app.pano_fov_target = (app.pano_fov_target / 1.1).clamp(0.35, 1.6);
                app.invalidate();
                return;
            }
            let (vw, vh) = app.content();
            let fit = View::fit_zoom(app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
            app.zoom_target = (app.zoom_target * 1.1).clamp(min_zoom(fit), max_zoom(fit));
            app.zoom_anchor = (vw as f64 * 0.5, vh as f64 * 0.5);
            app.show_zoom_hint();
        }
        v if v == VK_OEM_MINUS.0 || v == VK_SUBTRACT.0 => {
            if app.pano_active {
                app.pano_fov_target = (app.pano_fov_target * 1.1).clamp(0.35, 1.6);
                app.invalidate();
                return;
            }
            let (vw, vh) = app.content();
            let fit = View::fit_zoom(app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
            app.zoom_target = (app.zoom_target / 1.1).clamp(min_zoom(fit), max_zoom(fit));
            app.zoom_anchor = (vw as f64 * 0.5, vh as f64 * 0.5);
            app.show_zoom_hint();
        }
        0x30 => {
            if app.pano_active {
                app.pano_yaw = 0.0;
                app.pano_pitch = 0.0;
                app.pano_fov = 75.0_f32.to_radians();
                app.pano_fov_target = 75.0_f32.to_radians();
                app.invalidate();
                return;
            }
            app.zoom_anim = None;
            app.stop_inertia();
            let (vw, vh) = app.content();
            app.view
                .reset_fit(app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
            app.zoom_target = app.view.zoom;
            app.show_zoom_hint();
        }
        0x31 => {
            if app.pano_active {
                app.pano_fov_target = 75.0_f32.to_radians();
                app.invalidate();
                return;
            }
            app.zoom_anim = None;
            app.stop_inertia();
            app.view
                .set_zoom_centered(1.0, app.image_dims.0, app.image_dims.1);
            app.zoom_target = 1.0;
            app.show_zoom_hint();
        }
        0x52 => app.rotate(true),
        _ => {}
    }
    unsafe {
        let _ = InvalidateRect(Some(app.hwnd), None, false);
    }
}

fn post_nc_click(hwnd: HWND) {
    let lp = ((20isize) << 16) | (200isize & 0xFFFF);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(hwnd), WM_LBUTTONDBLCLK, WPARAM(0), LPARAM(lp));
    }
}

fn process_memory_info() -> (u64, u64) {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        pmc.cb = size;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, size).is_ok() {
            (pmc.WorkingSetSize as u64, pmc.PeakWorkingSetSize as u64)
        } else {
            (0, 0)
        }
    }
}

fn pano_auto_dir(path: &std::path::Path) -> f32 {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .as_bytes();
    let mut h = 1469598103934665603u64;
    for b in name {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    if h & 1 == 0 {
        1.0
    } else {
        -1.0
    }
}


fn mouse_xy(l: LPARAM) -> (f32, f32) {
    // 鼠标坐标是 16 位有符号值；拖出窗口左侧/上方时会是负数。
    (loword(l) as i16 as f32, hiword(l) as i16 as f32)
}

fn loword(l: LPARAM) -> u16 {
    (l.0 as u32 & 0xFFFF) as u16
}

fn hiword(l: LPARAM) -> u16 {
    ((l.0 as u32 >> 16) & 0xFFFF) as u16
}
