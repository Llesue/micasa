//! 应用状态机：窗口、输入、绘制。

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_ESCAPE, VK_F11, VK_LEFT, VK_RIGHT, VK_ADD, VK_OEM_MINUS, VK_OEM_PLUS, VK_SUBTRACT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, PostQuitMessage, SetTimer, SetWindowPos, HTCAPTION, HTCLIENT,
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT,
    WM_SIZE, WM_TIMER,
};

use crate::decode::{Decoder, Event, Frame, WM_FRAME_READY};
use crate::files;
use crate::log;
use crate::render::{rect, Align, Bitmap, Color, Renderer, BG};
use crate::view::View;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

const TIMER_TICK: usize = 1;
const TICK_MS: u32 = 16;
const OVERLAY_IDLE: Duration = Duration::from_millis(2500);
const TITLE_H: f32 = 36.0;
const CAPSULE_W: f32 = 104.0;
const CAPSULE_H: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fullscreen,
    Window,
}

struct Loaded {
    bitmap: Bitmap,
    width: u32,
    height: u32,
}

struct Drag {
    start: (f32, f32),
    cx: f64,
    cy: f64,
    moved: bool,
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
    image_dims: (f64, f64),

    renderer: Renderer,
    backdrop: Option<Bitmap>,
    decoder: Decoder,
    gen: u64,
    decoded_side: u32,

    overlay_alpha: f32,
    last_input: Instant,
    drag: Option<Drag>,
    error: Option<String>,
    pressed_button: Option<usize>,
    shot_path: Option<String>,
    shot_done: bool,
    start_in_window: bool,
    toggled_once: bool,
}

pub fn run(path: PathBuf) -> Result<()> {
    // UI 线程用 STA：WIC/D2D/DWrite 以及后面的拖放都需要 COM
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    crate::window::register_class()?;

    let start = RECT { left: 0, top: 0, right: 960, bottom: 640 };
    let hwnd = crate::window::create(true, start)?;
    let mon = crate::window::monitor_rect(hwnd);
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
    let (w, h) = (
        (mon.right - mon.left).max(64) as u32,
        (mon.bottom - mon.top).max(64) as u32,
    );
    let mut renderer = Renderer::new(hwnd, w, h)?;
    log::line(&format!("renderer ok {}x{}", w, h));
    // 窗口还没显示，此时抓屏不会抓到自己
    let backdrop = crate::backdrop::capture_window(hwnd)
        .and_then(|snap| renderer.upload(snap.width, snap.height, &snap.pixels).ok());
    log::line(if backdrop.is_some() { "backdrop ok" } else { "backdrop none" });
    let decoder = Decoder::spawn(hwnd);
    let (folder, index) = files::siblings(&path);

    let app = App {
        hwnd,
        mode: Mode::Fullscreen,
        dpi: crate::window::dpi(hwnd),
        path,
        folder,
        index,
        view: View::default(),
        frame: None,
        image_dims: (0.0, 0.0),
        renderer,
        backdrop,
        decoder,
        gen: 0,
        decoded_side: 0,
        overlay_alpha: 1.0,
        last_input: Instant::now(),
        drag: None,
        error: None,
        pressed_button: None,
        shot_path: std::env::var("MICASA_SHOT").ok(),
        shot_done: false,
        start_in_window: std::env::var_os("MICASA_WINMODE").is_some(),
        toggled_once: false,
    };

    APP.with(|slot| *slot.borrow_mut() = Some(app));

    enter_fullscreen(hwnd, mon);
    log::line("window shown");
    crate::window::show(hwnd);
    unsafe {
        SetTimer(Some(hwnd), TIMER_TICK, TICK_MS, None);
    }

    APP.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            app.open_current();
        }
    });

    crate::window::message_loop();
    Ok(())
}

fn enter_fullscreen(hwnd: HWND, mon: RECT) {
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
        ((rc.right - rc.left).max(1) as f32, (rc.bottom - rc.top).max(1) as f32)
    }

    fn max_side(&self) -> u32 {
        let (w, h) = self.client();
        (((w.max(h) as f64) * 1.5) as u32).clamp(1024, 8192)
    }

    fn open_current(&mut self) {
        self.gen += 1;
        self.frame = None;
        self.error = None;
        self.decoded_side = 0;
        self.last_input = Instant::now();
        self.overlay_alpha = 1.0;
        let side = self.max_side();
        self.decoder.request(self.path.clone(), self.gen, side);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn apply_frame(&mut self, frame: Frame) {
        if frame.gen != self.gen {
            return;
        }
        if !self.decoder.is_latest(frame.gen) {
            return;
        }
        let first = self.frame.is_none();
        match self.renderer.upload(frame.width, frame.height, &frame.pixels) {
            Ok(bitmap) => {
                self.frame = Some(Loaded {
                    bitmap,
                    width: frame.width,
                    height: frame.height,
                });
                self.image_dims = (frame.width as f64, frame.height as f64);
                log::line(&format!(
                    "frame {} {}x{}",
                    frame.gen, frame.width, frame.height
                ));
                self.decoded_side = self.decoded_side.max(frame.width.max(frame.height));
                let (vw, vh) = self.client();
                if first {
                    self.view.reset_fit(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
                } else {
                    self.view.clamp(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
                }
                self.error = None;
                if self.start_in_window && !self.toggled_once {
                    self.toggled_once = true;
                    self.toggle_mode();
                }
            }
            Err(e) => {
                self.error = Some(format!("显示失败: {e}"));
            }
        }
        self.last_input = Instant::now();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn layout(&self) -> Layout {
        let (cw, ch) = self.client();
        let d = self.dpi;
        let capsule_w = CAPSULE_W * d;
        let capsule_h = CAPSULE_H * d;
        let capsule = rect(cw - 12.0 * d - capsule_w, 6.0 * d, capsule_w, capsule_h);
        let arrows = (40.0 * d, ch * 0.5);
        Layout {
            width: cw,
            height: ch,
            title_h: TITLE_H * d,
            capsule,
            left_arrow: (24.0 * d + 20.0 * d, arrows.1),
            right_arrow: (cw - 24.0 * d - 20.0 * d, arrows.1),
            arrow_r: 20.0 * d,
        }
    }

    fn image_screen_rect(&self) -> Option<(f64, f64, f64, f64)> {
        if self.frame.is_none() {
            return None;
        }
        let (vw, vh) = self.client();
        let (x, y, w, h) = self
            .view
            .image_rect(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        let mut origin = POINT::default();
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut origin);
        }
        Some((
            origin.x as f64 + x,
            origin.y as f64 + y,
            w,
            h,
        ))
    }

    fn toggle_mode(&mut self) {
        match self.mode {
            Mode::Fullscreen => {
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
                let scale = (wi / w).min(hi / h).min(1.0);
                let ww = (w * scale).max(320.0);
                let wh = (h * scale).max(240.0);
                let cx = x + w * 0.5;
                let cy = y + h * 0.5;
                let left = (cx - ww * 0.5).clamp(work.left as f64, (work.right as f64 - ww).max(work.left as f64));
                let top = (cy - wh * 0.5).clamp(work.top as f64, (work.bottom as f64 - wh).max(work.top as f64));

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
                self.mode = Mode::Window;
                // 窗口正好包住图片：居中
                let (vw, vh) = self.client();
                let _ = self.renderer.resize(vw as u32, vh as u32);
                self.view.cx = self.image_dims.0 * 0.5;
                self.view.cy = self.image_dims.1 * 0.5;
                self.view.clamp(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
            }
            Mode::Window => {
                let mon = crate::window::monitor_rect(self.hwnd);
                enter_fullscreen(self.hwnd, mon);
                self.mode = Mode::Fullscreen;
                let (vw, vh) = self.client();
                let _ = self.renderer.resize(vw as u32, vh as u32);
                self.view.clamp(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn navigate(&mut self, delta: isize) {
        if self.folder.len() < 2 {
            return;
        }
        let len = self.folder.len() as isize;
        let next = (self.index as isize + delta).clamp(0, len - 1) as usize;
        if next == self.index {
            return;
        }
        self.index = next;
        self.path = self.folder[next].clone();
        self.open_current();
    }

    fn rotate(&mut self, clockwise: bool) {
        let path = self.path.clone();
        let ok = crate::rotate::rotate(&path, clockwise);
        match ok {
            Ok(()) => {
                self.last_input = Instant::now();
                // 方向和尺寸都变了，重新解一次
                self.gen += 1;
                let side = self.max_side();
                self.decoder.request(self.path.clone(), self.gen, side);
            }
            Err(message) => {
                self.error = Some(message);
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }

    fn draw(&mut self) {
        let (cw, ch) = self.client();
        if let Err(_e) = self.renderer.begin() {
            return;
        }

        if self.mode == Mode::Window {
            self.renderer.fill(rect(0.0, 0.0, cw, ch), BG);
        } else {
            if let Some(bd) = &self.backdrop {
                self.renderer.image(bd, rect(0.0, 0.0, cw, ch), 1.0);
            }
            self.renderer.fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.45));
        }

        if let Some(loaded) = &self.frame {
            let (x, y, w, h) = self
                .view
                .image_rect(self.image_dims.0, self.image_dims.1, cw as f64, ch as f64);
            let dst = rect(x as f32, y as f32, w as f32, h as f32);
            let _ = self.renderer.image(&loaded.bitmap, dst, 1.0);
        }

        let layout = self.layout();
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

            let name = self
                .path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            self.renderer
                .text(
                    &name,
                    rect(24.0 * self.dpi, 11.0 * self.dpi, cw - 200.0 * self.dpi, layout.title_h),
                    13.0,
                    Color::rgba(255, 255, 255, 0.65 * a),
                    Align::Left,
                )
                .ok();

            // 一整条胶囊
            self.renderer
                .fill_round(layout.capsule, 13.0 * self.dpi, Color::rgba(16, 16, 18, 0.55 * a));
            self.renderer.stroke_round(
                layout.capsule,
                13.0 * self.dpi,
                Color::rgba(255, 255, 255, 0.14 * a),
                1.0,
            );

            let icons = ["⇱", "↺", "↻", "✕"];
            for (i, glyph) in icons.iter().enumerate() {
                let slot = layout.capsule.left + (i as f32) * 26.0 * self.dpi;
                if self.pressed_button == Some(i) {
                    self.renderer.fill_round(
                        rect(
                            slot + 2.0 * self.dpi,
                            layout.capsule.top + 3.0 * self.dpi,
                            22.0 * self.dpi,
                            20.0 * self.dpi,
                        ),
                        8.0 * self.dpi,
                        Color::rgba(255, 255, 255, 0.20 * a),
                    );
                }
                self.renderer
                    .text(
                        glyph,
                        rect(slot, layout.capsule.top + 3.0 * self.dpi, 26.0 * self.dpi, 22.0 * self.dpi),
                        15.0,
                        Color::rgba(255, 255, 255, 0.85 * a),
                        Align::Center,
                    )
                    .ok();
            }

            if self.folder.len() > 1 {
                let r = layout.arrow_r;
                for (cx, glyph, enabled) in [
                    (layout.left_arrow.0, "‹", self.index > 0),
                    (layout.right_arrow.0, "›", self.index + 1 < self.folder.len()),
                ] {
                    if !enabled {
                        continue;
                    }
                    let _ = self.renderer.fill_round(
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

        if let Some(err) = &self.error {
            self.renderer
                .text(
                    err,
                    rect(0.0, ch * 0.5 - 20.0, cw, 40.0),
                    14.0,
                    Color::rgba(255, 120, 120, 1.0),
                    Align::Center,
                )
                .ok();
        }

        if !self.shot_done {
            if let Some(path) = &self.shot_path {
                if self.frame.is_some() {
                    self.renderer.snapshot = Some(path.clone());
                    self.shot_done = true;
                }
            }
        }
        let _ = self.renderer.end();
    }

    fn tick(&mut self) {
        let idle = self.last_input.elapsed() > OVERLAY_IDLE;
        let target = if idle { 0.0 } else { 1.0 };
        if (self.overlay_alpha - target).abs() > 0.01 {
            self.overlay_alpha += (target - self.overlay_alpha) * 0.25;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        // 放大后请求更高分辨率的解码
        if let Some(loaded) = &self.frame {
            let need = (self.image_dims.0 * self.view.zoom).max(self.image_dims.1 * self.view.zoom);
            let decoded = loaded.width.max(loaded.height) as f64;
            if need > decoded * 1.4 && self.decoded_side < (self.max_side() * 2) {
                self.decoded_side = (self.max_side() * 2).max(self.decoded_side + 1);
                let gen = self.gen;
                self.decoder.refine(self.path.clone(), gen, self.max_side());
                self.decoded_side = self.max_side();
            }
        }
    }

    fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.last_input = Instant::now();
        if self.overlay_alpha < 0.99 {
            self.overlay_alpha = 1.0;
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        let (vw, vh) = self.client();
        if let Some(drag) = &mut self.drag {
            let dx = (x - drag.start.0) as f64;
            let dy = (y - drag.start.1) as f64;
            if dx.abs() > 2.0 || dy.abs() > 2.0 {
                drag.moved = true;
            }
            self.view.cx = drag.cx - dx / self.view.zoom;
            self.view.cy = drag.cy - dy / self.view.zoom;
            self.view.clamp(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    fn hit_button(&self, x: f32, y: f32) -> Option<usize> {
        let layout = self.layout();
        if x < layout.capsule.left
            || x > layout.capsule.right
            || y < layout.capsule.top
            || y > layout.capsule.bottom
        {
            return None;
        }
        let slot = ((x - layout.capsule.left) / (26.0 * self.dpi)).floor() as i32;
        if (0..4).contains(&slot) {
            Some(slot as usize)
        } else {
            None
        }
    }

    fn on_lbutton_down(&mut self, x: f32, y: f32) {
        self.last_input = Instant::now();
        if let Some(b) = self.hit_button(x, y) {
            self.pressed_button = Some(b);
            return;
        }
        // 点在图片上：放大后开始平移
        let (vw, vh) = self.client();
        let (ix, iy, iw, ih) = self
            .view
            .image_rect(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        let inside = (x as f64) >= ix
            && (x as f64) <= ix + iw
            && (y as f64) >= iy
            && (y as f64) <= iy + ih;
        let zoomed = self.view.zoom > View::fit_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64) + 1e-6;

        if inside && zoomed {
            self.drag = Some(Drag {
                start: (x, y),
                cx: self.view.cx,
                cy: self.view.cy,
                moved: false,
            });
        } else if !inside && self.mode == Mode::Fullscreen {
            // 全屏下点空白：切窗口
            self.toggle_mode();
        }
    }

    fn on_lbutton_up(&mut self, x: f32, y: f32) {
        if let Some(b) = self.pressed_button.take() {
            if self.hit_button(x, y) == Some(b) {
                match b {
                    0 => self.toggle_mode(),
                    1 => self.rotate(false),
                    2 => self.rotate(true),
                    3 => crate::window::close(self.hwnd),
                    _ => {}
                }
            }
            return;
        }
        self.drag = None;
    }

    fn on_double_click(&mut self, x: f32, y: f32) {
        if self.hit_button(x, y).is_some() {
            return;
        }
        let (vw, vh) = self.client();
        let fit = View::fit_zoom(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        if self.view.is_fit(self.image_dims.0, self.image_dims.1, vw as f64, vh as f64) {
            self.view
                .set_zoom_centered(1.0, self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        } else {
            self.view.set_zoom_centered(fit, self.image_dims.0, self.image_dims.1, vw as f64, vh as f64);
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn on_wheel(&mut self, screen: (i32, i32), delta: f32) {
        self.last_input = Instant::now();
        let mut pt = POINT { x: screen.0, y: screen.1 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut pt);
        }
        let (vw, vh) = self.client();
        let factor = 1.1_f64.powf(delta as f64);
        self.view.zoom_at(
            factor,
            (pt.x as f64, pt.y as f64),
            self.image_dims.0,
            self.image_dims.1,
            vw as f64,
            vh as f64,
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
}

struct Layout {
    width: f32,
    height: f32,
    title_h: f32,
    capsule: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
    left_arrow: (f32, f32),
    right_arrow: (f32, f32),
    arrow_r: f32,
}

pub fn dispatch(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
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
            with_app(|app| {
                let (w, h) = app.client();
                let _ = app.renderer.resize(w as u32, h as u32);
                app.view.clamp(app.image_dims.0, app.image_dims.1, w as f64, h as f64);
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            });
            Some(LRESULT(0))
        }
        WM_TIMER if wparam.0 == TIMER_TICK => {
            with_app(|app| app.tick());
            None
        }
        WM_FRAME_READY => {
            with_app(|app| {
                while let Ok(ev) = app.decoder.events.try_recv() {
                    match ev {
                        Event::Frame(frame) => app.apply_frame(frame),
                        Event::Error { gen, message } => {
                            if gen == app.gen {
                                app.error = Some(message);
                                unsafe {
                                    let _ = InvalidateRect(Some(app.hwnd), None, false);
                                }
                            }
                        }
                    }
                }
            });
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE => {
            let x = loword(lparam) as f32;
            let y = hiword(lparam) as f32;
            with_app(|app| app.on_mouse_move(x, y));
            None
        }
        WM_LBUTTONDOWN => {
            let x = loword(lparam) as f32;
            let y = hiword(lparam) as f32;
            with_app(|app| app.on_lbutton_down(x, y));
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let x = loword(lparam) as f32;
            let y = hiword(lparam) as f32;
            with_app(|app| app.on_lbutton_up(x, y));
            Some(LRESULT(0))
        }
        WM_LBUTTONDBLCLK => {
            let x = loword(lparam) as f32;
            let y = hiword(lparam) as f32;
            with_app(|app| app.on_double_click(x, y));
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let screen = (loword(lparam) as i16 as i32, hiword(lparam) as i16 as i32);
            with_app(|app| app.on_wheel(screen, delta));
            Some(LRESULT(0))
        }
        WM_KEYDOWN => {
            with_app(|app| on_key(app, wparam.0 as u16));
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
                let (cw, _ch) = app.client();
                let d = app.dpi;
                if app.hit_button(pt.x as f32, pt.y as f32).is_some() {
                    return Some(LRESULT(HTCLIENT as isize));
                }
                let in_title = pt.y >= 0
                    && (pt.y as f32) < TITLE_H * d
                    && (pt.x as f32) > 8.0 * d
                    && (pt.x as f32) < cw - 8.0 * d;
                if in_title {
                    return Some(LRESULT(HTCAPTION as isize));
                }
                None
            })
            .flatten()
        }
        _ => None,
    }
}

fn on_key(app: &mut App, vk: u16) {
    app.last_input = Instant::now();
    match vk {
        v if v == VK_ESCAPE.0 => crate::window::close(app.hwnd),
        v if v == VK_LEFT.0 => app.navigate(-1),
        v if v == VK_RIGHT.0 => app.navigate(1),
        v if v == VK_F11.0 => app.toggle_mode(),
        v if v == VK_OEM_PLUS.0 || v == VK_ADD.0 => {
            let (vw, vh) = app.client();
            app.view.zoom_at(1.1, (vw as f64 * 0.5, vh as f64 * 0.5), app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
        }
        v if v == VK_OEM_MINUS.0 || v == VK_SUBTRACT.0 => {
            let (vw, vh) = app.client();
            app.view.zoom_at(1.0 / 1.1, (vw as f64 * 0.5, vh as f64 * 0.5), app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
        }
        0x30 => {
            let (vw, vh) = app.client();
            app.view.reset_fit(app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
        }
        0x31 => {
            let (vw, vh) = app.client();
            app.view.set_zoom_centered(1.0, app.image_dims.0, app.image_dims.1, vw as f64, vh as f64);
        }
        0x52 => app.rotate(true),
        _ => {}
    }
    unsafe {
        let _ = InvalidateRect(Some(app.hwnd), None, false);
    }
}

fn loword(l: LPARAM) -> u16 {
    (l.0 as u32 & 0xFFFF) as u16
}

fn hiword(l: LPARAM) -> u16 {
    ((l.0 as u32 >> 16) & 0xFFFF) as u16
}

