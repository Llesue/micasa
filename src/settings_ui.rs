//! 设置模态框。全部 D2D 自绘，不引入原生控件。

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::render::{rect, Align, Color, Renderer};
use crate::settings::{
    AlphaBg, FullscreenBg, ImageAnim, OpenZoom, OverlayIdle, Settings, WheelMode, FORMAT_GROUPS,
};

const TEXT: Color = Color::rgba(255, 255, 255, 0.86);
const DIMTEXT: Color = Color::rgba(255, 255, 255, 0.46);
const FAINT: Color = Color::rgba(255, 255, 255, 0.10);
const HOVER: Color = Color::rgba(255, 255, 255, 0.07);
const SELECT: Color = Color::rgba(255, 255, 255, 0.16);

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
        }
    }

    pub fn show(&mut self) {
        self.open = true;
        self.active = true;
        self.target = 1.0;
        self.scroll = 0.0;
        self.mouse = None;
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
        let content_h = 10.0 * d
            + sec_h
            + 3.0 * row_h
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

        // 压暗背景
        r.fill(rect(0.0, 0.0, cw, ch), Color::rgba(0, 0, 0, 0.55 * a));
        r.fill_round(self.panel, 14.0 * d, Color::rgba(20, 20, 23, 0.97 * a));
        r.stroke_round(self.panel, 14.0 * d, fade(FAINT, a), 1.0);

        r.text(
            "设置",
            rect(x + pad, y + 15.0 * d, 200.0 * d, 24.0 * d),
            15.0 * d,
            fade(TEXT, a),
            Align::Left,
        )
        .ok();
        r.text(
            "修改立即生效",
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

        self.section(r, "外观", left, right, cy, d, a);
        cy += sec_h;
        self.row_segment(
            r, "透明图片背景",
            &["无", "白棋盘", "黑棋盘", "纯黑", "纯白"],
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
            r, "图像动画",
            &["跟随系统", "开启", "关闭"],
            match s.image_anim {
                ImageAnim::System => 0,
                ImageAnim::On => 1,
                ImageAnim::Off => 2,
            },
            1, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        self.row_segment(
            r, "全屏背景",
            &["桌面模糊", "纯黑"],
            match s.fs_bg {
                FullscreenBg::Backdrop => 0,
                FullscreenBg::Black => 1,
            },
            2, left, right, cy, row_h, d, a,
        );
        cy += row_h + gap;

        self.section(r, "交互", left, right, cy, d, a);
        cy += sec_h;
        self.row_segment(
            r, "工具栏自动隐藏",
            &["1 秒", "2.5 秒", "5 秒", "从不"],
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
            r, "滚轮行为",
            &["缩放", "翻页"],
            match s.wheel {
                WheelMode::Zoom => 0,
                WheelMode::Page => 1,
            },
            4, left, right, cy, row_h, d, a,
        );
        cy += row_h;
        self.row_toggle(r, "首尾循环", s.wrap, 5, left, right, cy, row_h, d, a);
        cy += row_h;
        self.row_toggle(r, "显示导航栏", s.nav_bar, 7, left, right, cy, row_h, d, a);
        cy += row_h;
        self.row_toggle(
            r,
            "详情默认展示",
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
            r, "打开时缩放",
            &["智能", "适应窗口", "100%"],
            match s.open_zoom {
                OpenZoom::Smart => 0,
                OpenZoom::Fit => 1,
                OpenZoom::Actual => 2,
            },
            6, left, right, cy, row_h, d, a,
        );
        cy += row_h + gap;

        self.section(r, "文件", left, right, cy, d, a);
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
                group.label,
                rect(cr.left + 24.0 * d, cr.top + 4.0 * d, (cr.right - cr.left) - 24.0 * d, 20.0 * d),
                12.0 * d,
                fade(if on { TEXT } else { DIMTEXT }, a),
                Align::Left,
            )
            .ok();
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
            "恢复默认",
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
            "完成",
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
        2 => {
            s.fs_bg = [FullscreenBg::Backdrop, FullscreenBg::Black][opt];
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
        _ => {}
    }
}
