//! 缩放与平移的状态与数学。
//!
//! 约定：
//! - `zoom`  屏幕 DIP / 图像像素
//! - `cx,cy` 视口中心对应的图像坐标
//!
//! 用"中心点"而不是"左上角偏移"来表示位置，夹紧逻辑会简单很多：
//! 图片比视口大时限制中心点范围，比视口小时直接居中。

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub zoom: f64,
    pub cx: f64,
    pub cy: f64,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 1.0, cx: 0.0, cy: 0.0 }
    }
}

impl View {
    /// 视口 fit 比例：留 5% 边距，所以乘 0.9
    pub fn fit_zoom(iw: f64, ih: f64, vw: f64, vh: f64) -> f64 {
        if iw <= 0.0 || ih <= 0.0 || vw <= 0.0 || vh <= 0.0 {
            return 1.0;
        }
        (vw / iw).min(vh / ih) * 0.9
    }

    pub fn reset_fit(&mut self, iw: f64, ih: f64, vw: f64, vh: f64) {
        self.zoom = Self::fit_zoom(iw, ih, vw, vh);
        self.cx = iw * 0.5;
        self.cy = ih * 0.5;
    }

    pub fn set_zoom_centered(&mut self, zoom: f64, iw: f64, ih: f64, vw: f64, vh: f64) {
        self.zoom = zoom;
        self.cx = iw * 0.5;
        self.cy = ih * 0.5;
        self.clamp(iw, ih, vw, vh);
    }

    /// 以光标为锚点缩放。`cursor` 是相对视口左上角的坐标。
    pub fn zoom_at(
        &mut self,
        factor: f64,
        cursor: (f64, f64),
        iw: f64,
        ih: f64,
        vw: f64,
        vh: f64,
    ) {
        let fit = Self::fit_zoom(iw, ih, vw, vh);
        let min = (fit * 0.5).min(fit);
        let max = fit * 8.0;
        let new_zoom = (self.zoom * factor).clamp(min, max);
        if (new_zoom - self.zoom).abs() < f64::EPSILON {
            return;
        }

        // 光标下的图像坐标
        let dx = cursor.0 - vw * 0.5;
        let dy = cursor.1 - vh * 0.5;
        let ix = self.cx + dx / self.zoom;
        let iy = self.cy + dy / self.zoom;

        self.zoom = new_zoom;
        self.cx = ix - dx / self.zoom;
        self.cy = iy - dy / self.zoom;
        self.clamp(iw, ih, vw, vh);
    }

    pub fn pan(&mut self, dx: f64, dy: f64, iw: f64, ih: f64, vw: f64, vh: f64) {
        self.cx -= dx / self.zoom;
        self.cy -= dy / self.zoom;
        self.clamp(iw, ih, vw, vh);
    }

    /// 图片小于视口时居中，大于视口时不留空白
    pub fn clamp(&mut self, iw: f64, ih: f64, vw: f64, vh: f64) {
        let half_w = vw * 0.5 / self.zoom;
        let half_h = vh * 0.5 / self.zoom;

        if iw * self.zoom <= vw {
            self.cx = iw * 0.5;
        } else {
            self.cx = self.cx.clamp(half_w, iw - half_w);
        }

        if ih * self.zoom <= vh {
            self.cy = ih * 0.5;
        } else {
            self.cy = self.cy.clamp(half_h, ih - half_h);
        }
    }

    /// 图片在视口里的矩形（左上角 + 宽高），屏幕坐标，相对视口
    pub fn image_rect(&self, iw: f64, ih: f64, vw: f64, vh: f64) -> (f64, f64, f64, f64) {
        let w = iw * self.zoom;
        let h = ih * self.zoom;
        let x = vw * 0.5 - self.cx * self.zoom;
        let y = vh * 0.5 - self.cy * self.zoom;
        (x, y, w, h)
    }

    pub fn is_fit(&self, iw: f64, ih: f64, vw: f64, vh: f64) -> bool {
        (self.zoom - Self::fit_zoom(iw, ih, vw, vh)).abs() < 1e-6
    }
}
