//! 放大镜：准星、采样圈、钉住和 100% 放大图。

use super::*;

impl App {
    pub(super) fn set_loupe_active(&mut self, active: bool) {
        if active {
            if self.pano_active || self.view.zoom >= 0.999 || self.loupe_active {
                return;
            }
            self.loupe_active = true;
            self.loupe_pinned = false;
            if self.loupe_cursor.is_none() {
                let mut pt = POINT::default();
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut pt);
                }
                self.loupe_cursor = Some((pt.x as f32, pt.y as f32));
            }
        } else {
            if self.loupe_pinned {
                // 钉住后松开 Shift 不消失；等下一次点击/拖动再收起。
                return;
            }
            if !self.loupe_active {
                return;
            }
            self.loupe_active = false;
        }
        self.loupe_view = None;
        self.loupe_req = None;
        self.loupe_gen += 1;
        self.loupe_next = Instant::now();
        self.invalidate();
    }

    pub(super) fn dismiss_loupe(&mut self) {
        self.loupe_active = false;
        self.loupe_pinned = false;
        self.loupe_view = None;
        self.loupe_req = None;
        self.loupe_gen += 1;
        self.invalidate();
    }

    pub(super) fn loupe_contains(&self, x: f32, y: f32) -> bool {
        let (vw, vh) = self.content();
        let (ix, iy, iw, ih) = self.view.image_rect(
            self.image_dims.0,
            self.image_dims.1,
            vw as f64,
            vh as f64,
        );
        (x as f64) >= ix
            && (x as f64) <= ix + iw
            && (y as f64) >= iy
            && (y as f64) <= iy + ih
    }

    pub(super) fn set_loupe_point(&mut self, x: f32, y: f32) {
        if !self.loupe_active {
            return;
        }
        self.loupe_cursor = Some((x, y));
        self.loupe_pinned = true;
        self.loupe_view = None;
        self.loupe_req = None;
        self.loupe_gen += 1;
        self.loupe_next = Instant::now();
        self.invalidate();
    }

    pub(super) fn tick_loupe(&mut self, now: Instant) {
        // 未钉住时只显示光标，不提前解码放大图。
        if !self.loupe_active || !self.loupe_pinned {
            return;
        }
        if self.pano_active || self.view.zoom >= 0.999 {
            self.loupe_active = false;
            self.loupe_pinned = false;
            self.loupe_view = None;
            self.loupe_gen += 1;
            self.invalidate();
            return;
        }
        let Some((x, y)) = self.loupe_cursor else { return };
        let (vw, vh) = self.content();
        let (ix, iy, iw, ih) = self.view.image_rect(
            self.image_dims.0,
            self.image_dims.1,
            vw as f64,
            vh as f64,
        );
        if iw <= 0.0 || ih <= 0.0 || self.view.zoom <= 0.0 {
            return;
        }
        if (x as f64) < ix || (x as f64) > ix + iw || (y as f64) < iy || (y as f64) > iy + ih {
            return;
        }
        let img_x = (x as f64 - ix) / self.view.zoom;
        let img_y = (y as f64 - iy) / self.view.zoom;
        let (img_w, img_h) = self.image_dims;
        // 放大镜固定 100%：采样区域就是 LOUPE_DIAMETER 个图像像素。
        let source = LOUPE_DIAMETER as f64;
        let cw = source.min(img_w).max(2.0);
        let ch = source.min(img_h).max(2.0);
        let cx = (img_x - cw * 0.5).clamp(0.0, (img_w - cw).max(0.0));
        let cy = (img_y - ch * 0.5).clamp(0.0, (img_h - ch).max(0.0));
        if let Some(v) = &self.loupe_view {
            if (v.cursor.0 - x).abs() < 3.0 && (v.cursor.1 - y).abs() < 3.0 {
                return;
            }
        }
        let want = (x, y);
        if self.loupe_req == Some(want) {
            return;
        }
        if now < self.loupe_next {
            return;
        }
        self.loupe_next = now + Duration::from_millis(40);
        self.loupe_gen += 1;
        self.loupe_req = Some(want);
        let target = (LOUPE_DIAMETER * self.dpi).round() as u32;
        let policy = self.settings.cache_policy();
        let dec = self.loupe_decoder.get_or_insert_with(|| {
            Decoder::spawn_with_policy(self.hwnd, policy)
        });
        dec.crop(
            self.path.clone(),
            self.loupe_gen,
            CropRect {
                x: cx.round() as u32,
                y: cy.round() as u32,
                w: cw.round().max(1.0) as u32,
                h: ch.round().max(1.0) as u32,
            },
            target,
            self.page,
        );
    }

    pub(super) fn apply_loupe_frame(&mut self, frame: Frame) {
        if frame.gen != self.loupe_gen {
            return;
        }
        if frame.crop.is_none() {
            return;
        }
        let Some(cursor) = self.loupe_req else {
            return;
        };
        match self
            .renderer
            .upload(frame.width, frame.height, &frame.pixels)
        {
            Ok(bitmap) => {
                self.loupe_view = Some(LoupeView {
                    bitmap,
                    width: frame.width,
                    height: frame.height,
                    cursor,
                });
                self.invalidate();
            }
            Err(e) => log::line(&format!("loupe upload failed: {e}")),
        }
    }

    pub(super) fn draw_loupe(&mut self, vw: f32, vh: f32) {
        if !self.loupe_active || self.pano_active {
            return;
        }
        let Some((x, y)) = self.loupe_cursor else { return };
        let d = self.dpi;
        // 圆圈必须圈住“实际被采样的图像区域”，不能是固定像素大小；
        // 放大镜固定 100%，采样区域是 LOUPE_DIAMETER 个图像像素，换算成当前缩放的屏幕尺寸。
        let source_d = LOUPE_DIAMETER * self.view.zoom as f32;
        let source_r = (source_d * 0.5).max(4.0 * d);
        if !self.loupe_pinned {
            // 只画采样区域准星，不画放大图；点击后才钉住并显示旁边的放大圈。
            self.renderer.stroke_round(
                rect(x - source_r, y - source_r, source_r * 2.0, source_r * 2.0),
                source_r,
                Color::rgba(255, 255, 255, 0.78),
                1.5 * d,
            );
            let arm = 7.0 * d;
            let gap = 3.0 * d;
            let c = Color::rgba(255, 255, 255, 0.90);
            let shadow = Color::rgba(0, 0, 0, 0.55);
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let x0 = x + dx * gap;
                let y0 = y + dy * gap;
                let x1 = x + dx * (gap + arm);
                let y1 = y + dy * (gap + arm);
                self.renderer.line(x0 + 1.0, y0 + 1.0, x1 + 1.0, y1 + 1.0, shadow, 2.0 * d);
                self.renderer.line(x0, y0, x1, y1, c, 1.0 * d);
            }
            return;
        }
        let r = LOUPE_DIAMETER * 0.5 * d;
        let margin = 8.0 * d;
        let gap = 14.0 * d;
        let dist = r + gap;
        let candidates = [
            (x + dist, y - dist),
            (x - dist, y - dist),
            (x + dist, y + dist),
            (x - dist, y + dist),
            (x + dist, y),
            (x - dist, y),
            (x, y - dist),
            (x, y + dist),
        ];
        let mut center = None;
        for (cand_x, cand_y) in candidates {
            if cand_x >= r + margin
                && cand_x <= vw - r - margin
                && cand_y >= r + margin
                && cand_y <= vh - r - margin
            {
                center = Some((cand_x, cand_y));
                break;
            }
        }
        let (cx, cy) = center.unwrap_or((
            x.clamp(r + margin, (vw - r - margin).max(r + margin)),
            y.clamp(r + margin, (vh - r - margin).max(r + margin)),
        ));
        let circle = rect(cx - r, cy - r, r * 2.0, r * 2.0);
        self.renderer.fill_round(
            rect(cx - r + 2.0 * d, cy - r + 3.0 * d, r * 2.0, r * 2.0),
            r,
            Color::rgba(0, 0, 0, 0.35),
        );
        self.renderer
            .fill_round(circle, r, Color::rgba(12, 12, 15, 0.72));
        if let Some(v) = &self.loupe_view {
            if v.width > 0 && v.height > 0 {
                let scale = (r * 2.0 / v.width as f32).min(r * 2.0 / v.height as f32);
                let dw = v.width as f32 * scale;
                let dh = v.height as f32 * scale;
                let dst = rect(cx - dw * 0.5, cy - dh * 0.5, dw, dh);
                if self.renderer.push_circle_clip(cx, cy, r) {
                    self.renderer.image(&v.bitmap, dst, 1.0, true);
                    self.renderer.pop_circle_clip();
                }
            }
        } else if let Some(frame) = &self.frame {
            // 高清 loupe 解码期间先用当前主图对应区域占位，避免圆圈一直空白。
            let (iw, ih) = self.image_dims;
            if iw > 0.0 && ih > 0.0 && frame.width > 0 && frame.height > 0 {
                let (vw, vh) = self.content();
                let (ix, iy, _, _) =
                    self.view
                        .image_rect(iw, ih, vw as f64, vh as f64);
                if self.view.zoom > 0.0 {
                    let img_x = (x as f64 - ix) / self.view.zoom;
                    let img_y = (y as f64 - iy) / self.view.zoom;
                    let source = LOUPE_DIAMETER as f64;
                    let cw = source.min(iw).max(2.0);
                    let ch = source.min(ih).max(2.0);
                    let cx0 = (img_x - cw * 0.5).clamp(0.0, (iw - cw).max(0.0));
                    let cy0 = (img_y - ch * 0.5).clamp(0.0, (ih - ch).max(0.0));
                    let sx = (cx0 / iw * frame.width as f64) as f32;
                    let sy = (cy0 / ih * frame.height as f64) as f32;
                    let sw = (cw / iw * frame.width as f64) as f32;
                    let sh = (ch / ih * frame.height as f64) as f32;
                    let dst = rect(cx - r, cy - r, r * 2.0, r * 2.0);
                    if self.renderer.push_circle_clip(cx, cy, r) {
                        self.renderer
                            .image_region(&frame.bitmap, rect(sx, sy, sw, sh), dst, 0.92, false);
                        self.renderer.pop_circle_clip();
                    }
                }
            }
        }
        self.renderer.stroke_round(
            circle,
            r,
            Color::rgba(255, 255, 255, 0.58),
            1.5 * d,
        );
        // 钉住的采样区域；它和放大圆里的内容一一对应。
        self.renderer.stroke_round(
            rect(x - source_r, y - source_r, source_r * 2.0, source_r * 2.0),
            source_r,
            Color::rgba(255, 255, 255, 0.55),
            1.2 * d,
        );
        // 十字准星放在放大圈外，标在真实光标位置。
        let cgap = 3.0 * d;
        let arm = 7.0 * d;
        let cc = Color::rgba(255, 255, 255, 0.88);
        let shadow = Color::rgba(0, 0, 0, 0.55);
        for (dx, dy, len) in [(1.0, 0.0, arm), (-1.0, 0.0, arm), (0.0, 1.0, arm), (0.0, -1.0, arm)] {
            let x0 = x + dx * cgap;
            let y0 = y + dy * cgap;
            let x1 = x + dx * (cgap + len);
            let y1 = y + dy * (cgap + len);
            self.renderer.line(x0 + 1.0, y0 + 1.0, x1 + 1.0, y1 + 1.0, shadow, 2.2 * d);
            self.renderer.line(x0, y0, x1, y1, cc, 1.0 * d);
        }
    }
}
