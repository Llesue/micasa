//! 大图的按 LOD 层管理的 tile 金字塔缓存。
//! 每个 worker 复用 Decoder crop 通路，直接把 1024 源区域解成目标 mip 分辨率；
//! GPU 只保存当前显示所需的层级（floor/ceil LOD + 邻近环），按层独立 LRU 淘汰，
//! 活动集合永不参与淘汰，避免低倍率下“淘汰-重请求”抽动循环。

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::decode::{CachePolicy, CropRect, Decoder, Event};
use crate::render::{Bitmap, Renderer};
use windows::Win32::Foundation::HWND;

pub const TILE: u32 = 1024;
const WORKERS: usize = 3;
const TILE_FADE: f32 = 0.16;
const MAX_UPLOADS_PER_FRAME: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileKey {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub level: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct SourceKey {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl TileKey {
    fn source(self) -> SourceKey {
        SourceKey {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
        }
    }
}

struct Worker {
    decoder: Decoder,
    current: Option<(u64, TileKey)>,
}

struct LevelBitmap {
    w: u32,
    h: u32,
    bytes: usize,
    bmp: Bitmap,
    arrived: Instant,
    last_used: u64,
}

struct PendingUpload {
    key: TileKey,
    w: u32,
    h: u32,
    pixels: Arc<Vec<u8>>,
}

pub struct TileRing {
    workers: Vec<Worker>,
    issued: HashMap<u64, (u64, TileKey)>,
    tiles: HashMap<SourceKey, BTreeMap<u32, LevelBitmap>>,
    pending: Vec<PendingUpload>,
    bytes: usize,
    budget: usize,
    tight: bool,
    last_vram_check: Instant,
    next_gen: u64,
    next_used: u64,
    epoch: u64,
    pub active_keys: Vec<TileKey>,
    visible_len: usize,
    visible_coverage_len: usize,
    // 基准统计
    pub requests: u64,
    pub uploads: u64,
    pub evictions: u64,
    pub hits: u64,
    pub misses: u64,
    bench_req_at: Option<Instant>,
}

fn release_pixels(pixels: Arc<Vec<u8>>) {
    if let Ok(v) = Arc::try_unwrap(pixels) {
        crate::bufpool::release(v);
    }
}

impl TileRing {
    pub fn new(hwnd: HWND, policy: CachePolicy) -> Self {
        let mut workers = Vec::with_capacity(WORKERS);
        for i in 0..WORKERS {
            workers.push(Worker {
                decoder: Decoder::spawn_background(
                    hwnd,
                    if i == 0 { policy } else { CachePolicy::disabled() },
                ),
                current: None,
            });
        }
        Self {
            workers,
            issued: HashMap::new(),
            tiles: HashMap::new(),
            pending: Vec::new(),
            bytes: 0,
            budget: 192 * 1024 * 1024,
            tight: false,
            last_vram_check: Instant::now() - Duration::from_secs(2),
            next_gen: 1,
            next_used: 1,
            epoch: 1,
            active_keys: Vec::new(),
            visible_len: 0,
            visible_coverage_len: 0,
            requests: 0,
            uploads: 0,
            evictions: 0,
            hits: 0,
            misses: 0,
            bench_req_at: None,
        }
    }

    pub fn set_cache_policy(&mut self, policy: CachePolicy) {
        if let Some(w) = self.workers.first() {
            w.decoder.set_cache_policy(policy);
        }
    }

    fn recycle_entry(renderer: &mut Renderer, e: LevelBitmap) {
        renderer.recycle_bitmap(e.w, e.h, e.bmp);
    }

    /// 切图/旋转/页码变化：丢弃旧结果、CPU 待上传缓冲和 GPU 纹理。
    pub fn reset(&mut self, renderer: &mut Renderer) {
        self.epoch = self.epoch.wrapping_add(1);
        self.bench_req_at = None;
        self.issued.clear();
        for p in self.pending.drain(..) {
            release_pixels(p.pixels);
        }
        for (_, levels) in self.tiles.drain() {
            for (_, lb) in levels {
                Self::recycle_entry(renderer, lb);
            }
        }
        self.bytes = 0;
        self.active_keys.clear();
        self.visible_len = 0;
        self.visible_coverage_len = 0;
        for w in &mut self.workers {
            w.current = None;
        }
    }

    /// 离开 tile 模式（切图/缩回 base 足够清晰/等缓存）时取消在途与待上传任务，
    /// 保留已上传的各级 GPU 缓存供再次放大复用。
    pub fn cancel_work(&mut self) {
        for p in self.pending.drain(..) {
            release_pixels(p.pixels);
        }
        self.issued.clear();
        self.active_keys.clear();
        self.visible_len = 0;
        self.visible_coverage_len = 0;
        for w in &mut self.workers {
            w.current = None;
        }
    }

    /// 当前可见视口是否已有基础覆盖：App 先排每个源 tile 的较粗 fallback 级别，
    /// 再排较细级别；只要前 `visible_coverage_len` 个（每源 tile 的首个级别）就绪，
    /// 视口就已经被完整覆盖；更细级别的补清在后台淡入，不继续占用加载圆圈。
    pub fn visible_loading(&self) -> bool {
        if self.visible_coverage_len == 0 {
            return false;
        }
        self.active_keys
            .iter()
            .take(self.visible_coverage_len.min(self.active_keys.len()))
            .any(|k| {
                self.tiles
                    .get(&k.source())
                    .and_then(|levels| levels.get(&k.level))
                    .is_none()
            })
    }

    /// 最小化/低内存：释放除当前活动集合外的层级（必要时全部）。
    pub fn trim_inactive(&mut self, renderer: &mut Renderer, clear_all: bool) {
        let mut drop_list: Vec<(TileKey, u32, u32, Bitmap, usize)> = Vec::new();
        for (src, levels) in &self.tiles {
            for (lvl, lb) in levels {
                let key = TileKey {
                    x: src.x,
                    y: src.y,
                    w: src.w,
                    h: src.h,
                    level: *lvl,
                };
                if clear_all || !self.active_keys.contains(&key) {
                    drop_list.push((key, lb.w, lb.h, lb.bmp.clone(), lb.bytes));
                }
            }
        }
        for (key, w, h, bmp, bytes) in drop_list {
            if let Some(levels) = self.tiles.get_mut(&key.source()) {
                if levels.remove(&key.level).is_some() {
                    self.bytes = self.bytes.saturating_sub(bytes);
                    renderer.recycle_bitmap(w, h, bmp);
                    self.evictions += 1;
                }
                if levels.is_empty() {
                    self.tiles.remove(&key.source());
                }
            }
        }
        if clear_all {
            for p in self.pending.drain(..) {
                release_pixels(p.pixels);
            }
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn is_fading(&self) -> bool {
        let now = Instant::now();
        // 多留一小段尾部，保证淡入结束后还能再画一帧 alpha=1 的完整画面。
        let tail = Duration::from_secs_f32(TILE_FADE) + Duration::from_millis(60);
        self.tiles
            .values()
            .flat_map(|levels| levels.values())
            .any(|lb| now.duration_since(lb.arrived) < tail)
    }

    pub fn tight_memory(&self) -> bool {
        self.tight
    }

    pub fn memory_bytes(&self) -> usize {
        self.bytes
    }

    fn refresh_vram_budget(&mut self, renderer: &Renderer) {
        if self.last_vram_check.elapsed() < Duration::from_millis(750) {
            return;
        }
        self.last_vram_check = Instant::now();
        let Some((usage, budget)) = renderer.gpu_memory_info() else {
            return;
        };
        let new_budget = if budget < 1024 * 1024 * 1024 || usage > budget.saturating_mul(4) / 5 {
            64 * 1024 * 1024
        } else if budget < 2560 * 1024 * 1024 {
            112 * 1024 * 1024
        } else if budget >= 6 * 1024 * 1024 * 1024 && usage < budget / 2 {
            256 * 1024 * 1024
        } else {
            192 * 1024 * 1024
        };
        let new_tight = new_budget <= 112 * 1024 * 1024;
        if new_budget != self.budget || new_tight != self.tight {
            crate::log::line(&format!(
                "tile vram budget {:.0}MB usage={:.0}MB budget={:.0}MB tight={}",
                new_budget as f64 / 1048576.0,
                usage as f64 / 1048576.0,
                budget as f64 / 1048576.0,
                new_tight
            ));
        }
        self.budget = new_budget;
        self.tight = new_tight;
    }

    /// `keys` 已按严格优先级排序：可见视口（粗级别优先保证先覆盖，再细级别）
    /// -> 拖动前方外圈 -> 其余外圈。返回按同一顺序排列的缺失 tile(level)。
    pub fn set_dirty_used(&mut self, keys: &[TileKey], visible: &[TileKey]) -> Vec<TileKey> {
        let changed = self.active_keys != keys;
        self.visible_len = visible.len().min(keys.len());
        let mut sources: Vec<SourceKey> = Vec::new();
        for k in visible {
            let src = k.source();
            if !sources.contains(&src) {
                sources.push(src);
            }
        }
        self.visible_coverage_len = sources.len().min(keys.len());
        let mut keep = Vec::with_capacity(self.pending.len());
        for p in self.pending.drain(..) {
            if keys.contains(&p.key) {
                keep.push(p);
            } else {
                release_pixels(p.pixels);
            }
        }
        self.pending = keep;
        let mut missing = Vec::new();
        for k in keys {
            let existing = self
                .tiles
                .get_mut(&k.source())
                .and_then(|levels| levels.get_mut(&k.level));
            if let Some(lb) = existing {
                if changed {
                    self.hits += 1;
                }
                self.next_used = self.next_used.wrapping_add(1);
                lb.last_used = self.next_used;
            } else if self.pending.iter().any(|p| p.key == *k) {
                // 已在待上传队列
            } else {
                if changed {
                    self.misses += 1;
                }
                missing.push(*k);
            }
        }
        let busy: Vec<TileKey> = self
            .workers
            .iter()
            .filter_map(|w| w.current.map(|(_, k)| k))
            .collect();
        missing.retain(|k| !busy.contains(k));
        self.active_keys = keys.to_vec();
        missing
    }

    /// 提交缺失的 (source tile, level) 请求。可见级别优先，并允许抢占外圈 worker；
    /// 外圈只在有 worker 空闲或持有失效任务时派发。
    pub fn request(
        &mut self,
        path: &Path,
        page: u32,
        keys: &[TileKey],
        visible: &[TileKey],
        missing: Vec<TileKey>,
    ) {
        if self.bench_req_at.is_none() && !missing.is_empty() {
            self.bench_req_at = Some(Instant::now());
        }
        for key in missing {
            let is_vis = visible.contains(&key);
            let free = self.workers.iter().position(|w| w.current.is_none());
            let wi = if let Some(i) = free {
                Some(i)
            } else if is_vis {
                self.workers.iter().position(|w| {
                    w.current
                        .map(|(_, k)| !visible.contains(&k))
                        .unwrap_or(true)
                })
            } else {
                self.workers.iter().position(|w| {
                    w.current
                        .map(|(_, k)| !keys.contains(&k))
                        .unwrap_or(true)
                })
            };
            let Some(wi) = wi else { continue };
            if let Some((old_gen, _)) = self.workers[wi].current.take() {
                self.issued.remove(&old_gen);
            }
            let gen = self.next_gen;
            self.next_gen = self.next_gen.wrapping_add(1);
            self.issued.insert(gen, (self.epoch, key));
            self.workers[wi].current = Some((gen, key));
            self.requests += 1;
            let max_dim = key.w.max(key.h);
            let shift = key.level.min(10);
            // 目标 mip 长边；Decoder crop 内部下限为 64，极端低倍率仍避免 0 尺寸。
            let max_side = ((max_dim + (1u32 << shift) - 1) >> shift).max(64);
            self.workers[wi].decoder.crop(
                path.to_path_buf(),
                gen,
                CropRect {
                    x: key.x,
                    y: key.y,
                    w: key.w,
                    h: key.h,
                },
                max_side,
                page,
            );
        }
    }

    /// 轮询 worker 结果并按当前优先级上传（最多两张/帧）。先上传可见视口块。
    pub fn poll(&mut self, renderer: &mut Renderer) -> bool {
        self.refresh_vram_budget(renderer);
        let mut changed = false;
        for wi in 0..self.workers.len() {
            while let Ok(ev) = self.workers[wi].decoder.events.try_recv() {
                match ev {
                    Event::Frame(frame) => {
                        let Some((gen, key)) = self.workers[wi].current else {
                            release_pixels(frame.pixels);
                            continue;
                        };
                        if frame.gen != gen || frame.crop.is_none() {
                            release_pixels(frame.pixels);
                            continue;
                        }
                        let Some((epoch, issued_key)) = self.issued.remove(&frame.gen) else {
                            release_pixels(frame.pixels);
                            continue;
                        };
                        if epoch != self.epoch || issued_key != key {
                            release_pixels(frame.pixels);
                            continue;
                        }
                        self.workers[wi].current = None;
                        let bytes = (frame.width as usize)
                            .saturating_mul(frame.height as usize)
                            .saturating_mul(4);
                        if bytes > self.budget {
                            release_pixels(frame.pixels);
                            continue;
                        }
                        self.pending.push(PendingUpload {
                            key,
                            w: frame.width,
                            h: frame.height,
                            pixels: frame.pixels,
                        });
                    }
                    Event::CropFailed { gen, .. } | Event::Error { gen, .. } => {
                        if self.workers[wi].current.map(|(g, _)| g) == Some(gen) {
                            self.workers[wi].current = None;
                        }
                        self.issued.remove(&gen);
                    }
                    Event::CacheSample { .. } | Event::AnimFrame { .. } => {}
                }
            }
        }

        let mut uploads = 0;
        while uploads < MAX_UPLOADS_PER_FRAME {
            let mut keep = Vec::with_capacity(self.pending.len());
            for p in self.pending.drain(..) {
                if self.active_keys.contains(&p.key) {
                    keep.push(p);
                } else {
                    release_pixels(p.pixels);
                }
            }
            self.pending = keep;
            if self.pending.is_empty() {
                break;
            }
            let best = self
                .pending
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| {
                    self.active_keys
                        .iter()
                        .position(|k| k == &p.key)
                        .unwrap_or(usize::MAX)
                })
                .map(|(i, _)| i);
            let Some(best) = best else { break };
            let p = self.pending.remove(best);
            uploads += 1;
            let key = p.key;
            let bytes = p.w as usize * p.h as usize * 4;
            let Ok(bmp) = renderer.upload(p.w, p.h, &p.pixels) else {
                release_pixels(p.pixels);
                continue;
            };
            release_pixels(p.pixels);
            let src = key.source();
            if let Some(levels) = self.tiles.get_mut(&src) {
                if let Some(old) = levels.remove(&key.level) {
                    self.bytes = self.bytes.saturating_sub(old.bytes);
                    Self::recycle_entry(renderer, old);
                }
            }
            self.next_used = self.next_used.wrapping_add(1);
            let lb = LevelBitmap {
                w: p.w,
                h: p.h,
                bytes,
                bmp,
                arrived: Instant::now(),
                last_used: self.next_used,
            };
            self.tiles.entry(src).or_default().insert(key.level, lb);
            self.bytes += bytes;
            if self.uploads == 0 {
                if let Some(t0) = self.bench_req_at.take() {
                    if crate::log::bench_enabled() {
                        crate::log::line(&format!(
                            "bench tile_first_ms={:.1} size={}x{} level={}",
                            t0.elapsed().as_secs_f64() * 1000.0,
                            p.w,
                            p.h,
                            key.level
                        ));
                    }
                }
            }
            self.uploads += 1;
            self.evict(renderer);
            changed = true;
        }
        changed
    }

    fn evict(&mut self, renderer: &mut Renderer) {
        // 只淘汰不在当前活动集合里的层；活动集合按 LOD 选层后远小于预算，
        // 即使显存预算突然降低也绝不淘汰正在使用的层导致重请求循环。
        while self.bytes > self.budget {
            let mut victim: Option<(SourceKey, u32, u64)> = None;
            for (src, levels) in &self.tiles {
                for (lvl, lb) in levels {
                    let key = TileKey {
                        x: src.x,
                        y: src.y,
                        w: src.w,
                        h: src.h,
                        level: *lvl,
                    };
                    if self.active_keys.contains(&key) {
                        continue;
                    }
                    if victim
                        .map(|(_, _, used)| lb.last_used < used)
                        .unwrap_or(true)
                    {
                        victim = Some((*src, *lvl, lb.last_used));
                    }
                }
            }
            let Some((src, lvl, _)) = victim else { break };
            if let Some(levels) = self.tiles.get_mut(&src) {
                if let Some(old) = levels.remove(&lvl) {
                    self.bytes = self.bytes.saturating_sub(old.bytes);
                    Self::recycle_entry(renderer, old);
                    self.evictions += 1;
                }
                if levels.is_empty() {
                    self.tiles.remove(&src);
                }
            }
        }
    }

    /// 每帧绘制可见/环内已就绪瓦片。按当前显示比例选择相邻两级 mip，
    /// 小数 LOD 用 1-frac / frac 权重连续混合，无清晰度台阶。
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        renderer: &mut Renderer,
        ix2: f32,
        iy2: f32,
        iw2: f32,
        ih2: f32,
        img_w: f32,
        img_h: f32,
        opacity: f32,
        inverted: bool,
        pixelated: bool,
        animations: bool,
    ) {
        if img_w <= 0.0 || img_h <= 0.0 || iw2 <= 0.0 || ih2 <= 0.0 {
            return;
        }
        let scale = (iw2 / img_w).abs().max(1e-6);
        let lod = (-scale.log2()).max(0.0);
        let base_alpha = opacity.clamp(0.0, 1.0);
        let now = Instant::now();
        let fade_of = |lb: &LevelBitmap| -> f32 {
            if !animations {
                return 1.0;
            }
            let t = now.duration_since(lb.arrived).as_secs_f32();
            if t >= TILE_FADE {
                1.0
            } else {
                let p = (t / TILE_FADE).clamp(0.0, 1.0);
                1.0 - (1.0 - p).powi(3)
            }
        };
        for (src, levels) in &self.tiles {
            if levels.is_empty() {
                continue;
            }
            let dst = crate::render::rect(
                ix2 + src.x as f32 / img_w * iw2,
                iy2 + src.y as f32 / img_h * ih2,
                src.w as f32 / img_w * iw2,
                src.h as f32 / img_h * ih2,
            );
            let draw_level = |renderer: &mut Renderer, lb: &LevelBitmap, a: f32| {
                if a <= 0.001 {
                    return;
                }
                if inverted {
                    renderer.image_inverted(&lb.bmp, dst, a, pixelated, false);
                } else if pixelated {
                    renderer.image_pixelated(&lb.bmp, dst, a);
                } else {
                    renderer.image(&lb.bmp, dst, a, false);
                }
            };
            if base_alpha <= 0.001 {
                continue;
            }
            let l0 = lod.floor() as u32;
            let l1 = l0.saturating_add(1);
            let frac = (lod - l0 as f32).clamp(0.0, 1.0);
            let b0 = levels.get(&l0);
            let b1 = levels.get(&l1);
            match (b0, b1) {
                (Some(a0), Some(a1)) if frac > 0.001 => {
                    let fa1 = fade_of(a1);
                    let fa0 = fade_of(a0);
                    draw_level(renderer, a1, base_alpha * fa1);
                    draw_level(renderer, a0, base_alpha * (1.0 - frac) * fa0);
                }
                (Some(a0), _) if frac <= 0.001 || b1.is_none() => {
                    let fa0 = fade_of(a0);
                    draw_level(renderer, a0, base_alpha * fa0);
                }
                (None, Some(a1)) => {
                    let fa1 = fade_of(a1);
                    draw_level(renderer, a1, base_alpha * fa1);
                }
                (None, None) => {
                    if let Some((_, near)) = levels
                        .iter()
                        .min_by_key(|(lvl, _)| (((**lvl as f32 - lod).abs()) * 1000.0) as i64)
                    {
                        let f = fade_of(near);
                        draw_level(renderer, near, base_alpha * f);
                    }
                }
                _ => {}
            }
        }
    }
}
