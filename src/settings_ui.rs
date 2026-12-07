//! 设置模态框。全部 D2D 自绘，不引入原生控件。

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::i18n::t;
use crate::render::{rect, Align, Color, Renderer};
use crate::settings::{
    AlphaBg, BackgroundMode, ImageAnim, OpenZoom, OverlayIdle, Settings, TintColor, WheelMode,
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
    Format(usize),
    Reset,
    Done,
    Close,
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
    target: f32,
    mouse: Option<(f32, f32)>,
    scroll: f32,
    panel: D2D_RECT_F,
    content_rect: D2D_RECT_F,
    content_h: f32,
    view_h: f32,
    items: Vec<Item>,
    info_rects: Vec<(usize, D2D_RECT_F)>,
    info_buttons: Vec<(D2D_RECT_F, &'static str)>,
    info_hover: Option<usize>,
    info_pinned: bool,
    info_panel: D2D_RECT_F,
}

impl SettingsUi {
    pub fn new() -> Self {
        Self {
            open: false,
            active: false,
            alpha: 0.0,
            target: 0.0,
            mouse: None,
            scroll: 0.0,
            panel: rect(0.0, 0.0, 0.0, 0.0),
            content_rect: rect(0.0, 0.0, 0.0, 0.0),
            content_h: 0.0,
            view_h: 0.0,
            items: Vec::new(),
            info_rects: Vec::new(),
            info_buttons: Vec::new(),
            info_hover: None,
            info_pinned: false,
            info_panel: rect(0.0, 0.0, 0.0, 0.0),
        }
    }

    pub fn show(&mut self) {
        self.open = true;
        self.active = true;
        self.target = 1.0;
        self.scroll = 0.0;
        self.mouse = None;
        self.info_hover = None;
        self.info_pinned = false;
    }

    pub fn hide(&mut self) {
        self.open = false;
        self.target = 0.0;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 返回是否需要重绘
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.active {
            return false;
        }
        if (self.alpha - self.target).abs() > 0.001 {
            let k = 1.0 - (-dt * 18.0).exp();
            self.alpha += (self.target - self.alpha) * k;
            if self.target < 0.01 && self.alpha < 0.02 {
                self.alpha = 0.0;
                self.active = false;
                return true;
            }
            return true;
        }
        false
    }

    pub fn draw(&mut self, r: &mut Renderer, s: &Settings, d: f32, cw: f32, ch: f32) {
        if !self.active || self.alpha <= 0.001 {
            return;
        }
        let a = self.alpha;
        let pad = 24.0 * d;
        let row_h = 46.0 * d;
        let sec_h = 30.0 * d;
        let gap = 12.0 * d;
        let header_h = 54.0 * d;
        let footer_h = 58.0 * d;
        let formats_rows = FORMAT_GROUPS.len().div_ceil(3) as f32;
        let tint_row = if s.background == BackgroundMode::TintedAcrylic {
            1.0
        } else {
            0.0
        };
        let content_h = 10.0 * d
            + sec_h
            + (3.0 + tint_row) * row_h
            + gap
            + sec_h
            + 6.0 * row_h
            + gap
            + sec_h
            + formats_rows * 30.0 * d
            + 10.0 * d;

        let w = (560.0 * d).min(cw - 40.0 * d);
        let max_h = (ch - 56.0 * d).max(260.0 * d);
        let want_h = header_h + content_h + footer_h;
        let h = want_h.min(max_h);
        let x = (cw - w) * 0.5;
        let y = (ch - h) * 0.5;
        self.panel = rect(x, y, w, h);
        self.content_h = content_h;
        self.view_h = h - header_h - footer_h;
        self.content_rect = rect(x, y + header_h, w, self.view_h);
        let max_scroll = (content_h - self.view_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        self.items.clear();
        self.info_rects.clear();
        self.info_buttons.clear();

        // 压暗背景
        r.fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.55 * a));
        r.fill_round(self.panel, 14.0 * d, Color::rgba(20, 20, 23, 0.97 * a));
        r.stroke_round(self.panel, 14.0 * d, fade(FAINT, a), 1.0);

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
        self.row_segment(
            r, t("背景", "Background"),
            &[
                t("亚克力", "Acrylic"),
                "Mica",
                "Mica Alt",
                t("带色", "Tint"),
                t("图片模糊", "Blur"),
                t("纯黑", "Black"),
            ],
            match s.background {
                BackgroundMode::Acrylic => 0,
                BackgroundMode::Mica => 1,
                BackgroundMode::MicaAlt => 2,
                BackgroundMode::TintedAcrylic => 3,
                BackgroundMode::ImageBlur => 4,
                BackgroundMode::Black => 5,
            },
            9, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        if s.background == BackgroundMode::TintedAcrylic {
            self.row_segment(
                r, t("颜色", "Colour"),
                &[
                    t("自动", "Auto"),
                    t("蓝", "Blue"),
                    t("紫", "Purple"),
                    t("绿", "Green"),
                    t("橙", "Orange"),
                    t("粉", "Pink"),
                ],
                match s.tint {
                    TintColor::Auto => 0,
                    TintColor::Blue => 1,
                    TintColor::Purple => 2,
                    TintColor::Green => 3,
                    TintColor::Orange => 4,
                    TintColor::Pink => 5,
                },
                10, left, right, cy, row_h, d, a,
            );
            cy += row_h;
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
            if info_spec(group.key).is_some() {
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
    }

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
            if i == selected {
                r.fill_round(sr, 6.0 * d, fade(SELECT, a));
            } else if self.hover_rect(sr) {
                r.fill_round(sr, 6.0 * d, fade(HOVER, a));
            }
            r.text(
                opts[i],
                rect(sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top),
                12.0 * d,
                fade(
                    if i == selected {
                        Color::rgba(255, 255, 255, 0.95)
                    } else {
                        Color::rgba(255, 255, 255, 0.52)
                    },
                    a,
                ),
                Align::Center,
            )
            .ok();
            self.items.push(Item { rect: sr, kind: Kind::Segment { slot, opt: i } });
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

    fn hover_rect(&self, rect: D2D_RECT_F) -> bool {
        self.mouse
            .map(|(x, y)| contains(rect, x, y))
            .unwrap_or(false)
    }

    pub fn on_move(&mut self, x: f32, y: f32) -> bool {
        if !self.open {
            return false;
        }
        self.mouse = Some((x, y));
        if self.info_pinned {
            return true;
        }
        let over_icon = self
            .info_rects
            .iter()
            .find(|(_, r)| contains(*r, x, y))
            .map(|(i, _)| *i);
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

    pub fn on_down(&mut self, x: f32, y: f32, s: &mut Settings) -> Action {
        if !self.open {
            return Action::None;
        }
        if !contains(self.panel, x, y) {
            crate::log::line(&format!("settings down {x:.0},{y:.0} outside"));
            self.hide();
            return Action::Close;
        }
        if let Some((_, id)) = self
            .info_buttons
            .iter()
            .find(|(r, _)| contains(*r, x, y))
        {
            return Action::OpenStore(id);
        }
        if let Some((idx, _)) = self.info_rects.iter().find(|(_, r)| contains(*r, x, y)) {
            // 点 info 图标可把气泡钉住，方便慢慢移到 Store 按钮
            self.info_hover = Some(*idx);
            self.info_pinned = true;
            return Action::None;
        }
        if self.info_pinned && contains(self.info_panel, x, y) {
            return Action::None;
        }
        self.info_hover = None;
        self.info_pinned = false;
        let hit = self
            .items
            .iter()
            .position(|item| contains(item.rect, x, y) && self.item_visible(item));
        crate::log::line(&format!(
            "settings down {x:.0},{y:.0} panel=({:.0},{:.0},{:.0},{:.0}) hit={hit:?}",
            self.panel.left, self.panel.top, self.panel.right, self.panel.bottom
        ));
        let Some(i) = hit else {
            return Action::None;
        };
        match self.items[i].kind {
            Kind::Segment { slot, opt } => {
                set_segment(s, slot, opt);
                Action::Changed
            }
            Kind::Toggle { slot } => {
                if slot == 5 {
                    s.wrap = !s.wrap;
                } else if slot == 7 {
                    s.nav_bar = !s.nav_bar;
                } else if slot == 8 {
                    s.details_default = !s.details_default;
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
                BackgroundMode::Mica,
                BackgroundMode::MicaAlt,
                BackgroundMode::TintedAcrylic,
                BackgroundMode::ImageBlur,
                BackgroundMode::Black,
            ][opt];
        }
        10 => {
            s.tint = [
                TintColor::Auto,
                TintColor::Blue,
                TintColor::Purple,
                TintColor::Green,
                TintColor::Orange,
                TintColor::Pink,
            ][opt];
        }
        _ => {}
    }
}
