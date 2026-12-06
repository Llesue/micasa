//! 缩放与平移的状态与数学。
//!
//! 约定：
//! - `zoom`  屏幕 DIP / 图像像素
//! - `cx,cy` 视口中心对应的图像坐标
//!
//! 用"中心点"而不是"左上角偏移"来表示位置。位置完全由缩放锚点和拖动决定，
//! 不做自动夹紧或归中；只有打开、fit（0）和模式切换会显式居中。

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

    /// 智能打开：不再看扩展名。
    ///
    /// 大图（100% 放不进视口）→ fit；
    /// 其余图最多放大 4 倍，且不超过 fit；
    /// 极小图如果连 4 倍都太小，则保证显示长边至少为 fit 长边的 20%。
    pub fn smart_zoom(iw: f64, ih: f64, vw: f64, vh: f64) -> f64 {
        let s = iw.max(ih);
        let fit = Self::fit_zoom(iw, ih, vw, vh);
        if fit <= 1.0 {
            return fit;
        }
        let n = if fit >= 4.0 {
            4.0
        } else if fit >= 3.0 {
            3.0
        } else if fit >= 2.0 {
            2.0
        } else {
            0.0
        };
        let mut zoom = if n > 0.0 { n } else { fit };
        // fit 长边的 20% 作为极小图下限
        let floor = fit * 0.20;
        if zoom < floor {
            zoom = floor;
        }
        if s <= 128.0 {
            // 像素图标向上取整，保证不低于 20% 下限；但不能突破 fit
            let z = zoom.ceil();
            zoom = if z <= fit { z } else { fit };
        }
        zoom
    }

    pub fn reset_fit(&mut self, iw: f64, ih: f64, vw: f64, vh: f64) {
        self.zoom = Self::fit_zoom(iw, ih, vw, vh);
        self.cx = iw * 0.5;
        self.cy = ih * 0.5;
    }

    pub fn set_zoom_centered(&mut self, zoom: f64, iw: f64, ih: f64) {
        self.zoom = zoom;
        self.cx = iw * 0.5;
        self.cy = ih * 0.5;
    }

    /// 图片在视口里的矩形（左上角 + 宽高），屏幕坐标，相对视口
    pub fn image_rect(&self, iw: f64, ih: f64, vw: f64, vh: f64) -> (f64, f64, f64, f64) {
        let w = iw * self.zoom;
        let h = ih * self.zoom;
        let x = vw * 0.5 - self.cx * self.zoom;
        let y = vh * 0.5 - self.cy * self.zoom;
        (x, y, w, h)
    }

}
