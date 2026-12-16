//! 设置模态框。全部 D2D 自绘，不引入原生控件。

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::decode::ExtensionSupport;
use crate::i18n::t;
use crate::render::{rect, Align, Bitmap, Color, Renderer};
use crate::settings::{
    AlphaBg, BackgroundMode, ImageAnim, OpenZoom, OverlayIdle, Settings, SolidColor, WheelMode,
    FORMAT_GROUPS,
};

const TEXT: Color = Color::rgba(255, 255, 255, 0.86);
const DIMTEXT: Color = Color::rgba(255, 255, 255, 0.46);
const FAINT: Color = Color::rgba(255, 255, 255, 0.10);
const HOVER: Color = Color::rgba(255, 255, 255, 0.07);
const SELECT: Color = Color::rgba(255, 255, 255, 0.16);

struct InfoSpec {
    title: (&'static str, &'static str),
    detail: (&'static str, &'static str),
    buttons: &'static [((&'static str, &'static str), &'static str)],
}

const WEBP_INFO: InfoSpec = InfoSpec {
    title: ("需要 WebP 扩展", "WebP extension required"),
    detail: ("Microsoft Store: WebP Image Extension", "Microsoft Store: WebP Image Extension"),
    buttons: &[(("打开商店", "Open Store"), "9PG2DK419DRG")],
};

const HEIC_INFO: InfoSpec = InfoSpec {
    title: ("需要 HEIF + HEVC 扩展", "HEIF + HEVC extensions required"),
    detail: ("HEIF Image Extension + HEVC Video Extension", "HEIF Image Extension + HEVC Video Extension"),
    buttons: &[
        (("安装 HEIF", "Install HEIF"), "9PMMSR1CGPWG"),
        (("安装 HEVC", "Install HEVC"), "9NMZLZ57R3T7"),
    ],
};

const AVIF_INFO: InfoSpec = InfoSpec {
    title: ("需要 AV1 扩展", "AV1 extension required"),
    detail: ("Microsoft Store: AV1 Video Extension", "Microsoft Store: AV1 Video Extension"),
    buttons: &[(("打开商店", "Open Store"), "9MVZQVXJBQ9V")],
};

fn info_spec(key: &str) -> Option<&'static InfoSpec> {
    match key {
        "webp" | "webp_anim" => Some(&WEBP_INFO),
        "heic" => Some(&HEIC_INFO),
        "avif" => Some(&AVIF_INFO),
        _ => None,
    }
}

fn info_needed(key: &str, support: ExtensionSupport) -> bool {
    match key {
        "webp" | "webp_anim" => !support.webp,
        "heic" => !support.heic,
        "avif" => !support.avif,
        _ => false,
    }
}

fn format_label(key: &str) -> &'static str {
    match key {
        "jpeg" => "JPEG",
        "png" => "PNG",
        "gif" => "GIF",
        "bmp" => "BMP",
        "tiff" => "TIFF",
        "webp" => "WebP",
        "webp_anim" => t("WebP 动画", "WebP animation"),
        "heic" => "HEIC",
        "avif" => "AVIF",
        "ico" => "ICO",
        "jxr" => "JPEG XR",
        "dds" => "DDS",
        "svg" => "SVG",
        "raw" => t("RAW 预览", "RAW preview"),
        _ => "",
    }
}

fn fade(c: Color, a: f32) -> Color {
    Color(c.0, c.1, c.2, c.3 * a)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Segment { slot: usize, opt: usize },
    Toggle { slot: usize },
    Slider { slot: usize },
    ColorPreset { opt: usize },
    Format(usize),
    Reset,
    Done,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum ColorDrag {
    Sv,
    Hue,
}

struct Item {
    rect: D2D_RECT_F,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    None,
    Changed,
    Reset,
    Close,
    OpenStore(&'static str),
}

pub struct SettingsUi {
    pub open: bool,
    active: bool,
    alpha: f32,
    mouse: Option<(f32, f32)>,
    scroll: f32,
    panel: D2D_RECT_F,
    content_rect: D2D_RECT_F,
    content_h: f32,
    view_h: f32,
    slider_drag: Option<usize>,
    slider_tracks: Vec<(usize, D2D_RECT_F)>,
    color_open: bool,
    color_prev: Option<SolidColor>,
    color_drag: Option<ColorDrag>,
    picker_h: f32,
    picker_s: f32,
    picker_v: f32,
    picker_bmp: Option<Bitmap>,
    picker_hue: f32,
    sv_rect: D2D_RECT_F,
    hue_rect: D2D_RECT_F,
    color_panel: D2D_RECT_F,
    color_cancel: D2D_RECT_F,
    color_apply: D2D_RECT_F,
    dirty: bool,
    items: Vec<Item>,
    info_rects: Vec<(usize, D2D_RECT_F)>,
    info_buttons: Vec<(D2D_RECT_F, &'static str)>,
    info_hover: Option<usize>,
    info_pinned: bool,
    info_panel: D2D_RECT_F,
    /// 实际渲染/编辑的背景模式（Win10 无亚克力时 Acrylic 会落到 Glass）。
    view_bg: BackgroundMode,
    /// 亚克力模糊强度是否可调（只有 Win11 22H2+ 的 WUC 实时模糊支持）。
    acrylic_live_blur: bool,
}

impl SettingsUi {
    pub fn new() -> Self {
        Self {
            open: false,
            active: false,
            alpha: 0.0,
            mouse: None,
            scroll: 0.0,
            panel: rect(0.0, 0.0, 0.0, 0.0),
            content_rect: rect(0.0, 0.0, 0.0, 0.0),
            content_h: 0.0,
            view_h: 0.0,
            slider_drag: None,
            slider_tracks: Vec::new(),
            color_open: false,
            color_prev: None,
            color_drag: None,
            picker_h: 0.6,
            picker_s: 0.6,
            picker_v: 0.9,
            picker_bmp: None,
            picker_hue: -1.0,
            sv_rect: rect(0.0, 0.0, 0.0, 0.0),
            hue_rect: rect(0.0, 0.0, 0.0, 0.0),
            color_panel: rect(0.0, 0.0, 0.0, 0.0),
            color_cancel: rect(0.0, 0.0, 0.0, 0.0),
            color_apply: rect(0.0, 0.0, 0.0, 0.0),
            dirty: false,
            items: Vec::new(),
            info_rects: Vec::new(),
            info_buttons: Vec::new(),
            info_hover: None,
            info_pinned: false,
            info_panel: rect(0.0, 0.0, 0.0, 0.0),
            view_bg: BackgroundMode::Acrylic,
            acrylic_live_blur: false,
        }
    }

    pub fn show(&mut self) {
        self.open = true;
        self.active = true;
        self.alpha = 1.0;
        self.scroll = 0.0;
        self.mouse = None;
        self.slider_drag = None;
        self.color_drag = None;
        self.color_open = false;
        self.color_prev = None;
        self.dirty = false;
        self.info_hover = None;
        self.info_pinned = false;
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.active = false;
        self.alpha = 0.0;
        self.slider_drag = None;
        self.color_drag = None;
        self.color_open = false;
        self.color_prev = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_window(
        &mut self,
        r: &mut Renderer,
        s: &Settings,
        show_glass: bool,
        acrylic_ok: bool,
        view_bg: BackgroundMode,
        acrylic_live_blur: bool,
        support: ExtensionSupport,
        d: f32,
        cw: f32,
        ch: f32,
    ) {
        self.draw_inner(
            r,
            s,
            show_glass,
            acrylic_ok,
            view_bg,
            acrylic_live_blur,
            support,
            d,
            cw,
            ch,
            true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_inner(
        &mut self,
        r: &mut Renderer,
        s: &Settings,
        show_glass: bool,
        acrylic_ok: bool,
        view_bg: BackgroundMode,
        acrylic_live_blur: bool,
        support: ExtensionSupport,
        d: f32,
        cw: f32,
        ch: f32,
        standalone: bool,
    ) {
        if !self.active || self.alpha <= 0.001 {
            return;
        }
        self.view_bg = view_bg;
        self.acrylic_live_blur = acrylic_live_blur;
        let a = self.alpha;
        let pad = 24.0 * d;
        let row_h = 46.0 * d;
        let sec_h = 30.0 * d;
        let gap = 12.0 * d;
        let header_h = 54.0 * d;
        let footer_h = 58.0 * d;
        let formats_rows = FORMAT_GROUPS.len().div_ceil(3) as f32;
        let bg_rows = match view_bg {
            BackgroundMode::Acrylic => {
                if acrylic_live_blur {
                    4.0
                } else {
                    3.0
                }
            }
            BackgroundMode::Glass => 3.0,
            BackgroundMode::ImageBlur => 1.0,
            BackgroundMode::Solid => 2.0,
        };
        let content_h = 10.0 * d
            + sec_h
            + (3.0 + bg_rows) * row_h
            + gap
            + sec_h
            + 9.0 * row_h
            + gap
            + sec_h
            + formats_rows * 30.0 * d
            + 10.0 * d;

        let want_h = header_h + content_h + footer_h;
        let (w, h, x, y) = if standalone {
            (cw, ch, 0.0, 0.0)
        } else {
            let w = (560.0 * d).min(cw - 40.0 * d);
            let max_h = (ch - 56.0 * d).max(260.0 * d);
            let h = want_h.min(max_h);
            (w, h, (cw - w) * 0.5, (ch - h) * 0.5)
        };
        self.panel = rect(x, y, w, h);
        self.content_h = content_h;
        self.view_h = h - header_h - footer_h;
        self.content_rect = rect(x, y + header_h, w, self.view_h);
        let max_scroll = (content_h - self.view_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        self.items.clear();
        self.slider_tracks.clear();
        self.info_rects.clear();
        self.info_buttons.clear();

        if standalone {
            r.fill(self.panel, Color::rgba(20, 20, 23, a));
        } else {
            r.fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.55 * a));
            r.fill_round(self.panel, 14.0 * d, Color::rgba(20, 20, 23, 0.97 * a));
            r.stroke_round(self.panel, 14.0 * d, fade(FAINT, a), 1.0);
        }

        r.text(
            t("设置", "Settings"),
            rect(x + pad, y + 15.0 * d, 200.0 * d, 24.0 * d),
            15.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        r.text(
            t("修改立即生效", "Changes apply instantly"),
            rect(x + pad, y + 37.0 * d, 200.0 * d, 16.0 * d),
            11.0 * d,
            fade(DIMTEXT, a),
            Align::Left,
        )
        .ok();

        // 关闭
        let close = rect(x + w - 44.0 * d, y + 10.0 * d, 30.0 * d, 30.0 * d);
        if self.hover_rect(close) {
            r.fill_round(close, 8.0 * d, fade(HOVER, a));
        }
        let cc = fade(Color::rgba(255, 255, 255, 0.55), a);
        let cx = close.left + (close.right - close.left) * 0.5;
        let cy = close.top + (close.bottom - close.top) * 0.5;
        let e = 5.0 * d;
        r.line(cx - e, cy - e, cx + e, cy + e, cc, 1.4 * d);
        r.line(cx + e, cy - e, cx - e, cy + e, cc, 1.4 * d);
        self.items.push(Item { rect: close, kind: Kind::Close });

        // 内容
        r.push_clip(self.content_rect);
        let left = x + pad;
        let right = x + w - pad;
        let cw_ = right - left;
        let mut cy = self.content_rect.top + 10.0 * d - self.scroll;

        self.section(r, t("外观", "Appearance"), left, right, cy, d, a);
        cy += sec_h;
        self.row_segment(
            r, t("透明图片背景", "Transparent background"),
            &[
                t("无", "None"),
                t("白棋盘", "White checker"),
                t("黑棋盘", "Dark checker"),
                t("纯黑", "Black"),
                t("纯白", "White"),
            ],
            match s.alpha_bg {
                AlphaBg::None => 0,
                AlphaBg::CheckerLight => 1,
                AlphaBg::CheckerDark => 2,
                AlphaBg::Black => 3,
                AlphaBg::White => 4,
            },
            0, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        self.row_segment(
            r, t("图像动画", "Image animation"),
            &[
                t("跟随系统", "System"),
                t("开启", "On"),
                t("关闭", "Off"),
            ],
            match s.image_anim {
                ImageAnim::System => 0,
                ImageAnim::On => 1,
                ImageAnim::Off => 2,
            },
            1, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        if !acrylic_ok {
            // 系统没有可用的亚克力：直接展示实际使用的 [毛玻璃, 图片模糊, 纯色]。
            let bg_selected = match view_bg {
                BackgroundMode::ImageBlur => 1,
                BackgroundMode::Solid => 2,
                _ => 0,
            };
            self.row_segment(
                r,
                t("背景", "Background"),
                &[
                    t("毛玻璃", "Glass"),
                    t("图片模糊", "Image blur"),
                    t("纯色", "Solid"),
                ],
                bg_selected,
                14,
                left,
                right,
                cy,
                row_h,
                d,
                a,
            );
        } else if show_glass || view_bg == BackgroundMode::Glass {
            let bg_selected = match view_bg {
                BackgroundMode::Acrylic => 0,
                BackgroundMode::Glass => 1,
                BackgroundMode::ImageBlur => 2,
                BackgroundMode::Solid => 3,
            };
            self.row_segment(
                r,
                t("背景", "Background"),
                &[
                    t("亚克力", "Acrylic"),
                    t("毛玻璃", "Glass"),
                    t("图片模糊", "Image blur"),
                    t("纯色", "Solid"),
                ],
                bg_selected,
                9,
                left,
                right,
                cy,
                row_h,
                d,
                a,
            );
        } else {
            let bg_selected = match view_bg {
                BackgroundMode::ImageBlur => 1,
                BackgroundMode::Solid => 2,
                _ => 0,
            };
            self.row_segment(
                r,
                t("背景", "Background"),
                &[
                    t("亚克力", "Acrylic"),
                    t("图片模糊", "Image blur"),
                    t("纯色", "Solid"),
                ],
                bg_selected,
                10,
                left,
                right,
                cy,
                row_h,
                d,
                a,
            );
        }
        cy += row_h;
        if view_bg == BackgroundMode::ImageBlur {
            // 图片模糊只需要一个模糊度调节。
            self.row_slider(
                r,
                t("模糊", "Blur"),
                s.image_blur,
                27,
                left,
                right,
                cy,
                row_h,
                d,
                a,
            );
            cy += row_h;
        } else {
            self.row_color(r, s, left, right, cy, row_h, d, a);
            cy += row_h;
            let opacity = match view_bg {
                BackgroundMode::Acrylic => s.acrylic_opacity,
                BackgroundMode::Glass => s.glass_opacity,
                BackgroundMode::Solid => s.solid_opacity,
                BackgroundMode::ImageBlur => 0.0,
            };
            self.row_slider(
                r,
                t("不透明度", "Opacity"),
                opacity,
                23,
                left,
                right,
                cy,
                row_h,
                d,
                a,
            );
            cy += row_h;
            if view_bg == BackgroundMode::Acrylic {
                self.row_slider(
                    r,
                    t("噪点", "Noise"),
                    s.acrylic_noise,
                    24,
                    left,
                    right,
                    cy,
                    row_h,
                    d,
                    a,
                );
                cy += row_h;
                if acrylic_live_blur {
                    self.row_slider(
                        r,
                        t("模糊", "Blur"),
                        s.acrylic_blur,
                        25,
                        left,
                        right,
                        cy,
                        row_h,
                        d,
                        a,
                    );
                    cy += row_h;
                }
            } else if view_bg == BackgroundMode::Glass {
                self.row_slider(
                    r,
                    t("模糊", "Blur"),
                    s.glass_blur,
                    26,
                    left,
                    right,
                    cy,
                    row_h,
                    d,
                    a,
                );
                cy += row_h;
            }
        }
        cy += gap;

        self.section(r, t("交互", "Interaction"), left, right, cy, d, a);
        cy += sec_h;
        self.row_segment(
            r, t("工具栏自动隐藏", "Auto-hide toolbar"),
            &[
                t("1 秒", "1 s"),
                t("2.5 秒", "2.5 s"),
                t("5 秒", "5 s"),
                t("从不", "Never"),
            ],
            match s.overlay_idle {
                OverlayIdle::S1 => 0,
                OverlayIdle::S2_5 => 1,
                OverlayIdle::S5 => 2,
                OverlayIdle::Never => 3,
            },
            3, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        self.row_segment(
            r, t("滚轮行为", "Mouse wheel"),
            &[t("缩放", "Zoom"), t("翻页", "Page")],
            match s.wheel {
                WheelMode::Zoom => 0,
                WheelMode::Page => 1,
            },
            4, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        self.row_toggle(r, t("首尾循环", "Wrap around"), s.wrap, 5, left, right, cy, row_h, d, a);
        cy += row_h;
        self.row_toggle(r, t("总是显示导航栏", "Always show navigation bar"), s.nav_bar, 7, left, right, cy, row_h, d, a);
        cy += row_h;
        self.row_toggle(
            r,
            t("详情默认展示", "Show details by default"),
            s.details_default,
            8,
            left,
            right,
            cy,
            row_h,
            d,
            a,
        );
        cy += row_h;
        self.row_toggle(
            r,
            t("启动时全屏", "Start fullscreen"),
            s.start_fullscreen,
            11,
            left,
            right,
            cy,
            row_h,
            d,
            a,
        );
        cy += row_h;
        self.row_toggle(
            r,
            t("记忆窗口大小和位置", "Remember window size and position"),
            s.remember_window,
            12,
            left,
            right,
            cy,
            row_h,
            d,
            a,
        );
        cy += row_h;
        self.row_toggle(
            r,
            t("总是置顶", "Always on top"),
            s.always_on_top,
            13,
            left,
            right,
            cy,
            row_h,
            d,
            a,
        );
        cy += row_h;
        self.row_segment(
            r, t("打开时缩放", "Initial zoom"),
            &[
                t("智能", "Smart"),
                t("适应窗口", "Fit"),
                "100%",
            ],
            match s.open_zoom {
                OpenZoom::Smart => 0,
                OpenZoom::Fit => 1,
                OpenZoom::Actual => 2,
            },
            6, left, right, cy, row_h, d, a,
        );
        cy += row_h + gap;

        self.section(r, t("文件", "Formats"), left, right, cy, d, a);
        cy += sec_h;
        let cell_w = cw_ / 3.0;
        for (i, group) in FORMAT_GROUPS.iter().enumerate() {
            let col = (i % 3) as f32;
            let row = (i / 3) as f32;
            let cr = rect(
                left + col * cell_w,
                cy + row * 30.0 * d,
                cell_w - 6.0 * d,
                28.0 * d,
            );
            let on = s.formats[i];
            if self.hover_rect(cr) {
                r.fill_round(cr, 6.0 * d, fade(HOVER, a));
            }
            let box_ = rect(cr.left + 2.0 * d, cr.top + 5.0 * d, 16.0 * d, 16.0 * d);
            r.stroke_round(box_, 4.0 * d, fade(Color::rgba(255, 255, 255, 0.34), a), 1.0);
            if on {
                r.fill_round(box_, 4.0 * d, fade(Color::rgba(255, 255, 255, 0.92), a));
                let dark = fade(Color::rgba(20, 20, 23, 0.9), a);
                let l = box_.left;
                let t = box_.top;
                let sz = box_.right - box_.left;
                r.line(l + sz * 0.25, t + sz * 0.52, l + sz * 0.44, t + sz * 0.72, dark, 1.7 * d);
                r.line(l + sz * 0.44, t + sz * 0.72, l + sz * 0.76, t + sz * 0.30, dark, 1.7 * d);
            }
            r.text(
                format_label(group.key),
                rect(cr.left + 24.0 * d, cr.top + 4.0 * d, (cr.right - cr.left) - 48.0 * d, 20.0 * d),
                12.0 * d,
                fade(if on { TEXT } else { DIMTEXT }, a),
                Align::Left,
            )
            .ok();
            if info_needed(group.key, support) {
                let ir = rect(cr.right - 22.0 * d, cr.top + 7.0 * d, 14.0 * d, 14.0 * d);
                let hovered = self.info_hover == Some(i);
                r.stroke_round(
                    ir,
                    ir.right - ir.left,
                    fade(
                        if hovered {
                            Color::rgba(255, 255, 255, 0.75)
                        } else {
                            Color::rgba(255, 255, 255, 0.30)
                        },
                        a,
                    ),
                    1.0,
                );
                r.text(
                    "i",
                    rect(ir.left, ir.top - 1.0 * d, ir.right - ir.left, ir.bottom - ir.top),
                    9.0 * d,
                    fade(
                        if hovered {
                            Color::rgba(255, 255, 255, 0.85)
                        } else {
                            Color::rgba(255, 255, 255, 0.42)
                        },
                        a,
                    ),
                    Align::Center,
                )
                .ok();
                self.info_rects.push((i, ir));
            }
            self.items.push(Item { rect: cr, kind: Kind::Format(i) });
        }
        r.pop_clip();

        // 页脚
        let fy = y + h - footer_h;
        r.fill(
            rect(x + 1.0, fy, w - 2.0, 1.0),
            fade(Color::rgba(255, 255, 255, 0.08), a),
        );
        let reset = rect(x + pad, fy + 13.0 * d, 92.0 * d, 32.0 * d);
        if self.hover_rect(reset) {
            r.fill_round(reset, 8.0 * d, fade(HOVER, a));
        }
        r.text(
            t("恢复默认", "Reset"),
            rect(reset.left, reset.top, reset.right - reset.left, reset.bottom - reset.top),
            12.0 * d,
            fade(Color::rgba(255, 255, 255, 0.60), a),
            Align::Center,
        )
        .ok();
        self.items.push(Item { rect: reset, kind: Kind::Reset });

        let done = rect(x + w - pad - 76.0 * d, fy + 13.0 * d, 76.0 * d, 32.0 * d);
        let done_bg = if self.hover_rect(done) {
            Color::rgba(255, 255, 255, 1.0)
        } else {
            Color::rgba(255, 255, 255, 0.92)
        };
        r.fill_round(done, 8.0 * d, fade(done_bg, a));
        r.text(
            t("完成", "Done"),
            rect(done.left, done.top, done.right - done.left, done.bottom - done.top),
            12.0 * d,
            fade(Color::rgba(20, 20, 23, 0.92), a),
            Align::Center,
        )
        .ok();
        self.items.push(Item { rect: done, kind: Kind::Done });

        // 滚动条
        if self.content_h > self.view_h + 0.5 {
            let track = rect(
                x + w - 7.0 * d,
                self.content_rect.top,
                3.0 * d,
                self.view_h,
            );
            r.fill_round(track, 1.5 * d, fade(Color::rgba(255, 255, 255, 0.06), a));
            let frac = self.view_h / self.content_h;
            let th = (self.view_h * frac).max(18.0 * d);
            let max_scroll = self.content_h - self.view_h;
            let p = if max_scroll > 0.0 { self.scroll / max_scroll } else { 0.0 };
            let ty = self.content_rect.top + p * (self.view_h - th);
            r.fill_round(
                rect(track.left, ty, track.right - track.left, th),
                1.5 * d,
                fade(Color::rgba(255, 255, 255, 0.24), a),
            );
        }

        // 扩展格式的 info 提示
        self.info_panel = rect(0.0, 0.0, 0.0, 0.0);
        if let Some(idx) = self.info_hover {
            if let Some((_, icon)) = self.info_rects.iter().find(|(i, _)| *i == idx) {
                if let Some(group) = FORMAT_GROUPS.get(idx) {
                    if let Some(spec) = info_spec(group.key) {
                        let tw = 320.0 * d;
                        let th = 104.0 * d + (spec.buttons.len() as f32 - 1.0).max(0.0) * 0.0;
                        let mut tx = icon.left - 24.0 * d;
                        tx = tx.clamp(8.0 * d, cw - tw - 8.0 * d);
                        let ty = (icon.top - th - 8.0 * d).max(8.0 * d);
                        let tip = rect(tx, ty, tw, th);
                        self.info_panel = tip;
                        r.fill_round(tip, 9.0 * d, Color::rgba(18, 18, 22, 0.99 * a));
                        r.stroke_round(tip, 9.0 * d, Color::rgba(255, 255, 255, 0.16 * a), 1.0);
                        r.text(
                            t(spec.title.0, spec.title.1),
                            rect(tip.left + 14.0 * d, tip.top + 10.0 * d, tw - 28.0 * d, 18.0 * d),
                            11.5 * d,
                            fade(TEXT, a),
                            Align::Left,
                        )
                        .ok();
                        r.text(
                            t(spec.detail.0, spec.detail.1),
                            rect(tip.left + 14.0 * d, tip.top + 30.0 * d, tw - 28.0 * d, 16.0 * d),
                            10.0 * d,
                            fade(DIMTEXT, a),
                            Align::Left,
                        )
                        .ok();
                        let mut bx = tip.left + 14.0 * d;
                        for &((lz, le), id) in spec.buttons {
                            let bw = 130.0 * d;
                            let br = rect(bx, tip.top + 54.0 * d, bw, 26.0 * d);
                            r.fill_round(br, 7.0 * d, Color::rgba(255, 255, 255, 0.90 * a));
                            r.text(
                                t(lz, le),
                                rect(br.left, br.top, br.right - br.left, br.bottom - br.top),
                                10.5 * d,
                                Color::rgba(20, 20, 23, 0.92 * a),
                                Align::Center,
                            )
                            .ok();
                            self.info_buttons.push((br, id));
                            bx += bw + 8.0 * d;
                        }
                        r.text(
                            t("安装后请重启 micasa", "Restart micasa after installing"),
                            rect(tip.left + 14.0 * d, tip.top + 84.0 * d, tw - 28.0 * d, 14.0 * d),
                            9.0 * d,
                            fade(Color::rgba(255, 255, 255, 0.34), a),
                            Align::Left,
                        )
                        .ok();
                    }
                }
            }
        }

        if self.color_open {
            self.draw_color_modal(r, s, d, cw, ch, a);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        r: &mut Renderer,
        label: &str,
        left: f32,
        right: f32,
        y: f32,
        d: f32,
        a: f32,
    ) {
        r.text(
            label,
            rect(left, y + 4.0 * d, 120.0 * d, 18.0 * d),
            11.0 * d,
            fade(Color::rgba(255, 255, 255, 0.40), a),
            Align::Left,
        )
        .ok();
        let tw = r.measure(label, 11.0 * d);
        let lx = left + tw + 10.0 * d;
        if lx < right {
            r.line(lx, y + 13.0 * d, right, y + 13.0 * d, fade(FAINT, a), 1.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row_segment(
        &mut self,
        r: &mut Renderer,
        label: &str,
        opts: &[&str],
        selected: usize,
        slot: usize,
        left: f32,
        right: f32,
        y: f32,
        row_h: f32,
        d: f32,
        a: f32,
    ) {
        self.row_segment_disabled(
            r, label, opts, selected, slot, left, right, y, row_h, d, a, &[],
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn row_segment_disabled(
        &mut self,
        r: &mut Renderer,
        label: &str,
        opts: &[&str],
        selected: usize,
        slot: usize,
        left: f32,
        right: f32,
        y: f32,
        row_h: f32,
        d: f32,
        a: f32,
        disabled: &[usize],
    ) {
        let cy = y + row_h * 0.5;
        r.text(
            label,
            rect(left, cy - 10.0 * d, 170.0 * d, 20.0 * d),
            13.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        let widths: Vec<f32> = opts
            .iter()
            .map(|o| (r.measure(o, 12.0 * d) + 20.0 * d).max(46.0 * d))
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + 4.0 * d;
        let h = 28.0 * d;
        let mut sx = right - total;
        let container = rect(sx, cy - h * 0.5, total, h);
        r.fill_round(container, 8.0 * d, fade(Color::rgba(255, 255, 255, 0.05), a));
        sx += 2.0 * d;
        for (i, w) in widths.iter().enumerate() {
            let sr = rect(sx, cy - h * 0.5 + 2.0 * d, *w, h - 4.0 * d);
            let off = disabled.contains(&i);
            if !off {
                if i == selected {
                    r.fill_round(sr, 6.0 * d, fade(SELECT, a));
                } else if self.hover_rect(sr) {
                    r.fill_round(sr, 6.0 * d, fade(HOVER, a));
                }
            }
            r.text(
                opts[i],
                rect(sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top),
                12.0 * d,
                fade(
                    if off {
                        Color::rgba(255, 255, 255, 0.22)
                    } else if i == selected {
                        Color::rgba(255, 255, 255, 0.95)
                    } else {
                        Color::rgba(255, 255, 255, 0.52)
                    },
                    a,
                ),
                Align::Center,
            )
            .ok();
            if !off {
                self.items.push(Item { rect: sr, kind: Kind::Segment { slot, opt: i } });
            }
            sx += *w;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row_toggle(
        &mut self,
        r: &mut Renderer,
        label: &str,
        on: bool,
        slot: usize,
        left: f32,
        right: f32,
        y: f32,
        row_h: f32,
        d: f32,
        a: f32,
    ) {
        let cy = y + row_h * 0.5;
        r.text(
            label,
            rect(left, cy - 10.0 * d, 200.0 * d, 20.0 * d),
            13.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        let w = 42.0 * d;
        let h = 24.0 * d;
        let tr = rect(right - w, cy - h * 0.5, w, h);
        r.fill_round(
            tr,
            12.0 * d,
            fade(
                if on {
                    Color::rgba(255, 255, 255, 0.85)
                } else {
                    Color::rgba(255, 255, 255, 0.14)
                },
                a,
            ),
        );
        let kr = 9.0 * d;
        let kx = if on {
            tr.right - 3.0 * d - kr
        } else {
            tr.left + 3.0 * d + kr
        };
        r.fill_round(
            rect(kx - kr, cy - kr, kr * 2.0, kr * 2.0),
            kr,
            fade(
                if on {
                    Color::rgba(20, 20, 23, 0.92)
                } else {
                    Color::rgba(255, 255, 255, 0.72)
                },
                a,
            ),
        );
        self.items.push(Item { rect: tr, kind: Kind::Toggle { slot } });
    }

    #[allow(clippy::too_many_arguments)]
    fn row_slider(
        &mut self,
        r: &mut Renderer,
        label: &str,
        value: f32,
        slot: usize,
        left: f32,
        right: f32,
        y: f32,
        row_h: f32,
        d: f32,
        a: f32,
    ) {
        let cy = y + row_h * 0.5;
        r.text(
            label,
            rect(left, cy - 10.0 * d, 170.0 * d, 20.0 * d),
            13.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        let v = value.clamp(0.0, 1.0);
        let track = rect(right - 190.0 * d, cy - 3.0 * d, 150.0 * d, 6.0 * d);
        r.fill_round(track, 3.0 * d, fade(Color::rgba(255, 255, 255, 0.14), a));
        let fill = rect(track.left, track.top, (track.right - track.left) * v, track.bottom - track.top);
        r.fill_round(fill, 3.0 * d, fade(Color::rgba(255, 255, 255, 0.72), a));
        let kx = track.left + (track.right - track.left) * v;
        r.fill_round(
            rect(kx - 6.0 * d, cy - 6.0 * d, 12.0 * d, 12.0 * d),
            6.0 * d,
            fade(Color::rgba(255, 255, 255, 0.96), a),
        );
        r.text(
            &format!("{:.0}%", v * 100.0),
            rect(right - 30.0 * d, cy - 10.0 * d, 30.0 * d, 20.0 * d),
            11.0 * d,
            fade(DIMTEXT, a),
            Align::Center,
        )
        .ok();
        self.slider_tracks.push((slot, track));
        // 命中区覆盖圆点和整行高度：圆点直径 12 DIP，只按 6 DIP 的轨道判定
        // 会让点在圆点上下半部或轨道附近时完全没反应。
        let hit = rect(
            track.left - 12.0 * d,
            cy - 16.0 * d,
            (track.right - track.left) + 24.0 * d,
            32.0 * d,
        );
        self.items.push(Item {
            rect: hit,
            kind: Kind::Slider { slot },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn row_color(
        &mut self,
        r: &mut Renderer,
        s: &Settings,
        left: f32,
        right: f32,
        y: f32,
        row_h: f32,
        d: f32,
        a: f32,
    ) {
        let cy = y + row_h * 0.5;
        r.text(
            t("颜色", "Colour"),
            rect(left, cy - 10.0 * d, 170.0 * d, 20.0 * d),
            13.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        let preset_count = 6.0;
        let gap = 8.0 * d;
        let sw = 22.0 * d;
        let custom_w = 60.0 * d;
        let mut x = right - (preset_count * (sw + gap) + custom_w + gap);
        let current = self.bg_color(s);
        for opt in 0..6usize {
            let color = solid_for_opt(opt);
            let selected = current == color;
            let cr = rect(x, cy - sw * 0.5, sw, sw);
            if selected {
                r.fill_round(
                    rect(cr.left - 2.0 * d, cr.top - 2.0 * d, (cr.right - cr.left) + 4.0 * d, (cr.bottom - cr.top) + 4.0 * d),
                    (sw + 4.0 * d) * 0.5,
                    fade(Color::rgba(255, 255, 255, 0.92), a),
                );
            }
            let (rr, gg, bb) = color.rgb();
            r.fill_round(cr, sw * 0.5, Color::rgba(rr, gg, bb, 1.0));
            if !selected {
                r.stroke_round(
                    cr,
                    sw * 0.5,
                    fade(Color::rgba(255, 255, 255, 0.20), a),
                    1.0,
                );
            }
            self.items.push(Item {
                rect: cr,
                kind: Kind::ColorPreset { opt },
            });
            x += sw + gap;
        }
        let custom = rect(x, cy - 13.0 * d, custom_w, 26.0 * d);
        let custom_selected = matches!(current, SolidColor::Custom(..));
        if custom_selected || self.color_open {
            r.fill_round(custom, 6.0 * d, fade(SELECT, a));
        }
        r.text(
            t("自定义", "Custom"),
            rect(custom.left, custom.top, custom.right - custom.left, custom.bottom - custom.top),
            10.5 * d,
            fade(if custom_selected { TEXT } else { DIMTEXT }, a),
            Align::Center,
        )
        .ok();
        self.items.push(Item {
            rect: custom,
            kind: Kind::ColorPreset { opt: 6 },
        });
    }

    fn draw_color_modal(
        &mut self,
        r: &mut Renderer,
        _s: &Settings,
        d: f32,
        cw: f32,
        ch: f32,
        a: f32,
    ) {
        r.fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.50 * a));
        let w = (460.0 * d).min((cw - 40.0 * d).max(280.0 * d));
        let h = (340.0 * d).min((ch - 40.0 * d).max(260.0 * d));
        let x = (cw - w) * 0.5;
        let y = (ch - h) * 0.5;
        let panel = rect(x, y, w, h);
        self.color_panel = panel;
        r.fill_round(
            rect(x - 2.0 * d, y + 5.0 * d, w + 4.0 * d, h + 4.0 * d),
            16.0 * d,
            Color::rgba(0, 0, 0, 0.32 * a),
        );
        r.fill_round(panel, 14.0 * d, Color::rgba(22, 22, 26, 0.99 * a));
        r.stroke_round(panel, 14.0 * d, fade(Color::rgba(255, 255, 255, 0.16), a), 1.0);
        r.text(
            t("自定义背景颜色", "Custom background colour"),
            rect(x + 24.0 * d, y + 18.0 * d, w - 48.0 * d, 24.0 * d),
            15.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        r.text(
            t(
                "拖动色块和色相条选择颜色",
                "Drag the square and hue strip to pick a colour",
            ),
            rect(x + 24.0 * d, y + 40.0 * d, w - 48.0 * d, 16.0 * d),
            10.5 * d,
            fade(DIMTEXT, a),
            Align::Left,
        )
        .ok();

        let top = y + 66.0 * d;
        let footer = y + h - 56.0 * d;
        let sv_size = (footer - top - 10.0 * d)
            .clamp(100.0 * d, 210.0 * d)
            .min((w - 24.0 * d * 2.0 - 14.0 * d - 18.0 * d - 24.0 * d - 96.0 * d).max(100.0 * d));
        let sv = rect(x + 24.0 * d, top, sv_size, sv_size);
        let hue = rect(sv.right + 14.0 * d, top, 18.0 * d, sv_size);
        self.sv_rect = sv;
        self.hue_rect = hue;

        let qh = (self.picker_h.clamp(0.0, 1.0) * 128.0).round() / 128.0;
        if self.picker_bmp.is_none() || (self.picker_hue - qh).abs() > 0.0001 {
            let n = 128u32;
            let mut buf = vec![0u8; (n * n * 4) as usize];
            for yy in 0..n {
                let v = 1.0 - yy as f32 / (n - 1) as f32;
                for xx in 0..n {
                    let sat = xx as f32 / (n - 1) as f32;
                    let (rr, gg, bb) = hsv_to_rgb(qh, sat, v);
                    let o = ((yy * n + xx) * 4) as usize;
                    buf[o] = bb;
                    buf[o + 1] = gg;
                    buf[o + 2] = rr;
                    buf[o + 3] = 255;
                }
            }
            if let Ok(bmp) = r.upload(n, n, &buf) {
                self.picker_bmp = Some(bmp);
                self.picker_hue = qh;
            }
        }
        r.fill_round(sv, 8.0 * d, fade(Color::rgba(255, 255, 255, 0.05), a));
        if let Some(bmp) = &self.picker_bmp {
            r.image(bmp, sv, a, true);
        }
        r.stroke_round(sv, 8.0 * d, fade(FAINT, a), 1.0);
        for i in 0..192 {
            let hh = i as f32 / 191.0;
            let (rr, gg, bb) = hsv_to_rgb(hh, 1.0, 1.0);
            r.fill(
                rect(
                    hue.left,
                    hue.top + (hue.bottom - hue.top) * i as f32 / 191.0,
                    hue.right - hue.left,
                    (hue.bottom - hue.top) / 191.0 + 1.0,
                ),
                fade(Color::rgba(rr, gg, bb, 1.0), a),
            );
        }
        r.stroke_round(hue, 8.0 * d, fade(FAINT, a), 1.0);
        let sx = sv.left + (sv.right - sv.left) * self.picker_s;
        let sy = sv.top + (sv.bottom - sv.top) * (1.0 - self.picker_v);
        r.stroke_round(
            rect(sx - 7.0 * d, sy - 7.0 * d, 14.0 * d, 14.0 * d),
            7.0 * d,
            fade(Color::rgba(255, 255, 255, 0.96), a),
            2.0 * d,
        );
        let hy = hue.top + (hue.bottom - hue.top) * self.picker_h;
        r.line(
            hue.left - 3.0 * d,
            hy,
            hue.right + 3.0 * d,
            hy,
            fade(Color::rgba(255, 255, 255, 0.96), a),
            2.0 * d,
        );

        let info_x = hue.right + 24.0 * d;
        let (rr, gg, bb) = hsv_to_rgb(self.picker_h, self.picker_s, self.picker_v);
        let preview = rect(info_x, top, 56.0 * d, 56.0 * d);
        r.fill_round(preview, 10.0 * d, fade(Color::rgba(rr, gg, bb, 1.0), a));
        r.stroke_round(
            preview,
            10.0 * d,
            fade(Color::rgba(255, 255, 255, 0.22), a),
            1.0,
        );
        r.text(
            &format!("#{rr:02X}{gg:02X}{bb:02X}"),
            rect(info_x, top + 68.0 * d, 150.0 * d, 20.0 * d),
            12.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        r.text(
            t(
                "取消会恢复原来的颜色",
                "Cancel restores the previous colour",
            ),
            rect(
                info_x,
                top + 94.0 * d,
                (panel.right - 24.0 * d - info_x).max(80.0 * d),
                42.0 * d,
            ),
            9.0 * d,
            fade(DIMTEXT, a),
            Align::Left,
        )
        .ok();

        let bw = 84.0 * d;
        let bh = 32.0 * d;
        let by = footer + 12.0 * d;
        let apply = rect(x + w - 24.0 * d - bw, by, bw, bh);
        let cancel = rect(apply.left - 10.0 * d - bw, by, bw, bh);
        self.color_apply = apply;
        self.color_cancel = cancel;
        r.fill_round(
            cancel,
            8.0 * d,
            fade(
                if self.hover_rect(cancel) {
                    HOVER
                } else {
                    Color::rgba(255, 255, 255, 0.04)
                },
                a,
            ),
        );
        r.text(
            t("取消", "Cancel"),
            rect(cancel.left, cancel.top, cancel.right - cancel.left, cancel.bottom - cancel.top),
            11.5 * d,
            fade(DIMTEXT, a),
            Align::Center,
        )
        .ok();
        let apply_bg = if self.hover_rect(apply) {
            Color::rgba(255, 255, 255, 1.0)
        } else {
            Color::rgba(255, 255, 255, 0.92)
        };
        r.fill_round(apply, 8.0 * d, fade(apply_bg, a));
        r.text(
            t("应用", "Apply"),
            rect(apply.left, apply.top, apply.right - apply.left, apply.bottom - apply.top),
            11.5 * d,
            fade(Color::rgba(20, 20, 23, 0.92), a),
            Align::Center,
        )
        .ok();
    }

    fn bg_color(&self, s: &Settings) -> SolidColor {
        match self.view_bg {
            BackgroundMode::Acrylic => s.acrylic_color,
            BackgroundMode::Glass => s.glass_color,
            BackgroundMode::ImageBlur => s.solid_color,
            BackgroundMode::Solid => s.solid_color,
        }
    }

    fn set_bg_color(&self, s: &mut Settings, color: SolidColor) {
        match self.view_bg {
            BackgroundMode::Acrylic => s.acrylic_color = color,
            BackgroundMode::Glass => s.glass_color = color,
            BackgroundMode::ImageBlur => {}
            BackgroundMode::Solid => s.solid_color = color,
        }
    }

    fn set_slider_value(&self, s: &mut Settings, slot: usize, value: f32) {
        let v = value.clamp(0.0, 1.0);
        match slot {
            23 => match self.view_bg {
                BackgroundMode::Acrylic => s.acrylic_opacity = v,
                BackgroundMode::Glass => s.glass_opacity = v,
                BackgroundMode::ImageBlur => {}
                BackgroundMode::Solid => s.solid_opacity = v,
            },
            24 => s.acrylic_noise = v,
            25 => s.acrylic_blur = v,
            26 => s.glass_blur = v,
            27 => s.image_blur = v,
            _ => {}
        }
    }

    fn hover_rect(&self, rect: D2D_RECT_F) -> bool {
        self.mouse
            .map(|(x, y)| contains(rect, x, y))
            .unwrap_or(false)
    }

    pub fn on_move(&mut self, x: f32, y: f32, s: &mut Settings) -> bool {
        if !self.open {
            return false;
        }
        self.mouse = Some((x, y));
        if let Some(slot) = self.slider_drag {
            if let Some((_, track)) = self.slider_tracks.iter().find(|(s, _)| *s == slot) {
                let value = ((x - track.left) / (track.right - track.left).max(1.0)).clamp(0.0, 1.0);
                self.set_slider_value(s, slot, value);
                self.dirty = true;
            }
            return true;
        }
        if let Some(drag) = self.color_drag {
            match drag {
                ColorDrag::Sv => {
                    if (self.sv_rect.right - self.sv_rect.left) > 1.0 && (self.sv_rect.bottom - self.sv_rect.top) > 1.0 {
                        self.picker_s = ((x - self.sv_rect.left) / (self.sv_rect.right - self.sv_rect.left)).clamp(0.0, 1.0);
                        self.picker_v =
                            (1.0 - (y - self.sv_rect.top) / (self.sv_rect.bottom - self.sv_rect.top)).clamp(0.0, 1.0);
                    }
                }
                ColorDrag::Hue => {
                    if (self.hue_rect.bottom - self.hue_rect.top) > 1.0 {
                        self.picker_h =
                            ((y - self.hue_rect.top) / (self.hue_rect.bottom - self.hue_rect.top)).clamp(0.0, 1.0);
                    }
                }
            }
            let (r, g, b) = hsv_to_rgb(self.picker_h, self.picker_s, self.picker_v);
            self.set_bg_color(s, SolidColor::Custom(r, g, b));
            self.dirty = true;
            return true;
        }
        if self.color_open {
            return true;
        }
        if self.info_pinned {
            return true;
        }
        let content_hit = contains(self.content_rect, x, y);
        let over_icon = if content_hit {
            self.info_rects
                .iter()
                .find(|(_, r)| contains(*r, x, y))
                .map(|(i, _)| *i)
        } else {
            None
        };
        let over_panel = contains(self.info_panel, x, y);
        // 图标到气泡之间有一小段空隙，用两者并集的扩展矩形连起来，
        // 否则鼠标移向 Store 按钮时提示会先消失。
        let bridge = self.info_hover.and_then(|idx| {
            let (_, icon) = self.info_rects.iter().find(|(i, _)| *i == idx)?;
            if self.info_panel.right <= self.info_panel.left {
                return None;
            }
            let l = icon.left.min(self.info_panel.left) - 12.0;
            let t = icon.top.min(self.info_panel.top) - 12.0;
            let r = icon.right.max(self.info_panel.right) + 12.0;
            let b = icon.bottom.max(self.info_panel.bottom) + 12.0;
            Some(rect(l, t, r - l, b - t))
        });
        let next = if over_icon.is_some() {
            over_icon
        } else if over_panel || bridge.map(|r| contains(r, x, y)).unwrap_or(false) {
            self.info_hover
        } else {
            None
        };
        self.info_hover = next;
        true
    }

    pub fn on_up(&mut self) {
        self.slider_drag = None;
        self.color_drag = None;
    }

    /// Esc / 点遮罩 / 取消：恢复打开取色弹窗前的颜色。
    pub fn cancel_color(&mut self, s: &mut Settings) -> bool {
        if !self.color_open {
            return false;
        }
        if let Some(prev) = self.color_prev.take() {
            self.set_bg_color(s, prev);
        }
        self.color_open = false;
        self.color_drag = None;
        self.dirty = true;
        crate::log::line("color modal cancel");
        true
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn is_adjusting(&self) -> bool {
        self.slider_drag.is_some() || self.color_drag.is_some()
    }

    pub fn on_down(&mut self, x: f32, y: f32, s: &mut Settings) -> Action {
        if !self.open {
            return Action::None;
        }
        let content_hit = contains(self.content_rect, x, y);
        if !contains(self.panel, x, y) {
            if self.color_open {
                self.cancel_color(s);
                return Action::Changed;
            }
            crate::log::line(&format!("settings down {x:.0},{y:.0} outside"));
            self.hide();
            return Action::Close;
        }
        if self.color_open {
            if contains(self.sv_rect, x, y) {
                self.color_drag = Some(ColorDrag::Sv);
                self.picker_s = ((x - self.sv_rect.left) / (self.sv_rect.right - self.sv_rect.left).max(1.0)).clamp(0.0, 1.0);
                self.picker_v =
                    (1.0 - (y - self.sv_rect.top) / (self.sv_rect.bottom - self.sv_rect.top).max(1.0)).clamp(0.0, 1.0);
                let (r, g, b) = hsv_to_rgb(self.picker_h, self.picker_s, self.picker_v);
                self.set_bg_color(s, SolidColor::Custom(r, g, b));
                self.dirty = true;
                return Action::Changed;
            }
            if contains(self.hue_rect, x, y) {
                self.color_drag = Some(ColorDrag::Hue);
                self.picker_h =
                    ((y - self.hue_rect.top) / (self.hue_rect.bottom - self.hue_rect.top).max(1.0)).clamp(0.0, 1.0);
                let (r, g, b) = hsv_to_rgb(self.picker_h, self.picker_s, self.picker_v);
                self.set_bg_color(s, SolidColor::Custom(r, g, b));
                self.dirty = true;
                return Action::Changed;
            }
            if contains(self.color_apply, x, y) {
                self.color_open = false;
                self.color_prev = None;
                self.color_drag = None;
                self.dirty = true;
                crate::log::line("color modal apply");
                return Action::Changed;
            }
            if contains(self.color_cancel, x, y) || !contains(self.color_panel, x, y) {
                self.cancel_color(s);
                return Action::Changed;
            }
            return Action::None;
        }
        if content_hit {
            if let Some((_, id)) = self
                .info_buttons
                .iter()
                .find(|(r, _)| contains(*r, x, y))
            {
                return Action::OpenStore(id);
            }
        }
        if content_hit {
            if let Some((idx, _)) = self.info_rects.iter().find(|(_, r)| contains(*r, x, y)) {
            // 点 info 图标可把气泡钉住，方便慢慢移到 Store 按钮
                self.info_hover = Some(*idx);
                self.info_pinned = true;
                return Action::None;
            }
        }
        if self.info_pinned && contains(self.info_panel, x, y) {
            return Action::None;
        }
        self.info_hover = None;
        self.info_pinned = false;
        let hit = self
            .items
            .iter()
            .position(|item| {
                if !contains(item.rect, x, y) || !self.item_visible(item) {
                    return false;
                }
                // 内容区控件必须点在可视内容区里，滚动出去的隐藏控件不能拦截点击。
                let content_kind = matches!(
                    item.kind,
                    Kind::Segment { .. }
                        | Kind::Toggle { .. }
                        | Kind::Format(_)
                        | Kind::Slider { .. }
                        | Kind::ColorPreset { .. }
                );
                !content_kind || content_hit
            });
        crate::log::line(&format!(
            "settings down {x:.0},{y:.0} panel=({:.0},{:.0},{:.0},{:.0}) hit={hit:?}",
            self.panel.left, self.panel.top, self.panel.right, self.panel.bottom
        ));
        let Some(i) = hit else {
            return Action::None;
        };
        match self.items[i].kind {
            Kind::Segment { slot, opt } => {
                if slot == 14 {
                    // [毛玻璃, 图片模糊, 纯色]：没有亚克力可选时保留 acrylic 语义，
                    // 以后升级到支持亚克力的系统能自动恢复。
                    match opt {
                        1 => s.background = BackgroundMode::ImageBlur,
                        2 => s.background = BackgroundMode::Solid,
                        _ => {
                            if matches!(
                                s.background,
                                BackgroundMode::Solid | BackgroundMode::ImageBlur
                            ) {
                                s.background = BackgroundMode::Acrylic;
                            }
                        }
                    }
                } else {
                    set_segment(s, slot, opt);
                }
                if slot == 9 || slot == 10 || slot == 14 {
                    self.color_open = false;
                }
                self.dirty = true;
                Action::Changed
            }
            Kind::Slider { slot } => {
                if let Some((_, track)) = self.slider_tracks.iter().find(|(s, _)| *s == slot) {
                    let value = ((x - track.left) / (track.right - track.left).max(1.0)).clamp(0.0, 1.0);
                    self.set_slider_value(s, slot, value);
                    self.slider_drag = Some(slot);
                    self.dirty = true;
                }
                Action::Changed
            }
            Kind::ColorPreset { opt } => {
                if opt == 6 {
                    let current = self.bg_color(s);
                    let (r, g, b) = match current {
                        SolidColor::Custom(r, g, b) => (r, g, b),
                        other => other.rgb(),
                    };
                    let (h, sat, v) = rgb_to_hsv(r, g, b);
                    self.picker_h = h;
                    self.picker_s = sat;
                    self.picker_v = v;
                    if !self.color_open {
                        self.color_prev = Some(current);
                    }
                    self.color_open = true;
                    self.set_bg_color(s, SolidColor::Custom(r, g, b));
                    crate::log::line(&format!("color modal open rgb={r},{g},{b}"));
                } else {
                    self.set_bg_color(s, solid_for_opt(opt));
                    self.color_open = false;
                }
                self.dirty = true;
                Action::Changed
            }
            Kind::Toggle { slot } => {
                if slot == 5 {
                    s.wrap = !s.wrap;
                } else if slot == 7 {
                    s.nav_bar = !s.nav_bar;
                } else if slot == 8 {
                    s.details_default = !s.details_default;
                } else if slot == 11 {
                    s.start_fullscreen = !s.start_fullscreen;
                } else if slot == 12 {
                    s.remember_window = !s.remember_window;
                    if !s.remember_window {
                        s.window_memory = None;
                    }
                } else if slot == 13 {
                    s.always_on_top = !s.always_on_top;
                }
                Action::Changed
            }
            Kind::Format(i) => {
                let on = s.formats[i];
                if on {
                    // 至少保留一个格式
                    if s.formats.iter().filter(|v| **v).count() > 1 {
                        s.formats[i] = false;
                    }
                } else {
                    s.formats[i] = true;
                }
                Action::Changed
            }
            Kind::Reset => {
                *s = Settings::default();
                Action::Reset
            }
            Kind::Done | Kind::Close => {
                self.hide();
                Action::Close
            }
        }
    }

    pub fn on_wheel(&mut self, _x: f32, _y: f32, delta: f32, d: f32) -> bool {
        if !self.open {
            return false;
        }
        let max_scroll = (self.content_h - self.view_h).max(0.0);
        if max_scroll > 0.0 {
            self.scroll = (self.scroll - delta * 80.0 * d).clamp(0.0, max_scroll);
        }
        true
    }

    fn item_visible(&self, item: &Item) -> bool {
        match item.kind {
            Kind::Segment { .. } | Kind::Toggle { .. } | Kind::Format(_) => {
                item.rect.top >= self.content_rect.top - 1.0
                    && item.rect.bottom <= self.content_rect.bottom + 1.0
            }
            _ => true,
        }
    }
}

fn solid_for_opt(opt: usize) -> SolidColor {
    match opt {
        1 => SolidColor::Charcoal,
        2 => SolidColor::Navy,
        3 => SolidColor::Forest,
        4 => SolidColor::Purple,
        5 => SolidColor::Brown,
        _ => SolidColor::Black,
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let r = r as f32 / 255.0;
    let g = g as f32 / 255.0;
    let b = b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 0.0001 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if max <= 0.0001 { 0.0 } else { d / max }, max)
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn set_segment(s: &mut Settings, slot: usize, opt: usize) {
    match slot {
        0 => {
            s.alpha_bg = [
                AlphaBg::None,
                AlphaBg::CheckerLight,
                AlphaBg::CheckerDark,
                AlphaBg::Black,
                AlphaBg::White,
            ][opt];
        }
        1 => {
            s.image_anim = [ImageAnim::System, ImageAnim::On, ImageAnim::Off][opt];
        }
        3 => {
            s.overlay_idle =
                [OverlayIdle::S1, OverlayIdle::S2_5, OverlayIdle::S5, OverlayIdle::Never][opt];
        }
        4 => {
            s.wheel = [WheelMode::Zoom, WheelMode::Page][opt];
        }
        6 => {
            s.open_zoom = [OpenZoom::Smart, OpenZoom::Fit, OpenZoom::Actual][opt];
        }
        9 => {
            s.background = [
                BackgroundMode::Acrylic,
                BackgroundMode::Glass,
                BackgroundMode::ImageBlur,
                BackgroundMode::Solid,
            ][opt];
        }
        10 => {
            s.background = [
                BackgroundMode::Acrylic,
                BackgroundMode::ImageBlur,
                BackgroundMode::Solid,
            ][opt];
        }
        _ => {}
    }
}
