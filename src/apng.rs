//! APNG 解码：PNG 解析 + zlib + 逐帧 dispose/blend 合成。
//!
//! 输出预乘 BGRA，和 GIF 动画共用 `gif::Anim`。
//! 支持 8bit 的灰度/RGB/调色板/灰度+alpha/RGBA，非隔行。

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::gif::{box_down, Anim, AnimFrame, AnimMeta};

struct Fctl {
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    delay_num: u16,
    delay_den: u16,
    dispose: u8,
    blend: u8,
}

struct FrameDef {
    ctl: Fctl,
    compressed: Vec<u8>,
}

struct Ihdr {
    width: u32,
    height: u32,
    depth: u8,
    color: u8,
    interlace: u8,
}

/// 只扫 PNG 的 chunk 头，确认 acTL 在 IDAT 之前，避免给普通 PNG 多做一次读盘。
pub fn is_apng(path: &Path) -> bool {
    static CACHE: std::sync::OnceLock<crate::probe::Cache<bool>> = std::sync::OnceLock::new();
    crate::probe::cached(&CACHE, path, || is_apng_uncached(path))
}

fn is_apng_uncached(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 8];
    if f.read_exact(&mut head).is_err() || head != [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return false;
    }
    loop {
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            return false;
        }
        let len = u32::from_be_bytes([ch[0], ch[1], ch[2], ch[3]]) as u64;
        match &ch[4..8] {
            b"acTL" => return true,
            b"IDAT" | b"IEND" => return false,
            _ => {
                if f.seek(SeekFrom::Current((len + 4) as i64)).is_err() {
                    return false;
                }
            }
        }
    }
}

pub fn decode(path: &Path, max_side: u32) -> Result<Anim, String> {
    let data = std::fs::read(path).map_err(|e| format!("读取 PNG 失败: {e}"))?;
    if !data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Err("不是 PNG".into());
    }

    let mut ihdr: Option<Ihdr> = None;
    let mut actl: Option<(u32, u16)> = None;
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut frames: Vec<FrameDef> = Vec::new();
    let mut pending: Option<Fctl> = None;
    let mut cur: Vec<u8> = Vec::new();
    let mut p = 8usize;
    let mut saw_data = false;

    while p + 12 <= data.len() {
        let len = u32::from_be_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]) as usize;
        if len > data.len() - p - 12 {
            break;
        }
        let typ = &data[p + 4..p + 8];
        let body = &data[p + 8..p + 8 + len];
        p += 12 + len;
        match typ {
            b"IHDR" if body.len() >= 13 => {
                ihdr = Some(Ihdr {
                    width: be32(&body[0..4]),
                    height: be32(&body[4..8]),
                    depth: body[8],
                    color: body[9],
                    interlace: body[12],
                });
            }
            b"acTL" if body.len() >= 8 => {
                // num_plays 是 u32，只取低 16 位
                let plays = be32(&body[4..8]).min(u16::MAX as u32) as u16;
                actl = Some((be32(&body[0..4]), plays));
            }
            b"PLTE" => {
                palette.clear();
                for c in body.as_chunks::<3>().0 {
                    palette.push([c[0], c[1], c[2], 255]);
                }
            }
            b"tRNS" => {
                if ihdr.as_ref().map(|h| h.color == 3).unwrap_or(false) {
                    for (i, a) in body.iter().enumerate() {
                        if let Some(entry) = palette.get_mut(i) {
                            entry[3] = *a;
                        }
                    }
                }
            }
            b"fcTL" if body.len() >= 26 => {
                let ctl = Fctl {
                    width: be32(&body[4..8]),
                    height: be32(&body[8..12]),
                    x: be32(&body[12..16]),
                    y: be32(&body[16..20]),
                    delay_num: u16::from_be_bytes([body[20], body[21]]),
                    delay_den: u16::from_be_bytes([body[22], body[23]]),
                    dispose: body[24],
                    blend: body[25],
                };
                if let Some(f) = pending.take() {
                    if !cur.is_empty() {
                        frames.push(FrameDef {
                            ctl: f,
                            compressed: std::mem::take(&mut cur),
                        });
                    }
                }
                pending = Some(ctl);
            }
            b"IDAT" => {
                saw_data = true;
                // 只有第一个 fcTL 出现在 IDAT 之前时，IDAT 才是第一帧
                if pending.is_some() {
                    cur.extend_from_slice(body);
                }
            }
            b"fdAT" if body.len() > 4 && pending.is_some() => {
                cur.extend_from_slice(&body[4..]);
            }
            b"IEND" => break,
            _ => {}
        }
    }
    if let Some(f) = pending.take() {
        if !cur.is_empty() {
            frames.push(FrameDef {
                ctl: f,
                compressed: cur,
            });
        }
    }

    let Some(h) = ihdr else {
        return Err("PNG 缺少 IHDR".into());
    };
    let Some((num_frames, plays)) = actl else {
        return Err("不是 APNG".into());
    };
    if !saw_data || frames.is_empty() {
        return Err("APNG 没有动画帧".into());
    }
    if h.depth != 8 || h.interlace != 0 {
        return Err("APNG 只支持 8bit 非隔行".into());
    }
    let bpp: usize = match h.color {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err("APNG 颜色类型不支持".into()),
    };
    if h.width == 0 || h.height == 0 || h.width as u64 * h.height as u64 > 16_000_000 {
        return Err("APNG 尺寸过大".into());
    }
    if h.color == 3 && palette.is_empty() {
        return Err("APNG 调色板缺失".into());
    }

    let sw = h.width;
    let sh = h.height;
    let target = max_side.max(64);
    let (ow, oh) = scaled_dims(sw, sh, target);
    let mut canvas = vec![0u8; (sw as usize * sh as usize * 4).max(4)];
    let mut out_frames: Vec<Vec<u8>> = Vec::new();
    let mut delays: Vec<u32> = Vec::new();
    let limit = frames.len().min(num_frames.max(1) as usize).min(512);

    for def in frames.iter().take(limit) {
        let fw = def.ctl.width;
        let fh = def.ctl.height;
        let fx = def.ctl.x;
        let fy = def.ctl.y;
        if fw == 0 || fh == 0 || fx as u64 + fw as u64 > sw as u64 || fy as u64 + fh as u64 > sh as u64 {
            return Err("APNG 帧越界".into());
        }
        let raw = inflate(&def.compressed)?;
        let pixels = unfilter(&raw, fw, fh, bpp)?;

        // dispose=previous 需要保存绘制前的区域
        let saved = if def.ctl.dispose == 2 {
            Some(copy_rect(&canvas, sw, fx, fy, fw, fh))
        } else {
            None
        };

        for y in 0..fh as usize {
            for x in 0..fw as usize {
                let si = (y * fw as usize + x) * bpp;
                let px = pixel(&pixels[si..si + bpp], h.color, &palette);
                let a = px[3] as u32;
                let src = [
                    ((px[2] as u32 * a + 127) / 255) as u8,
                    ((px[1] as u32 * a + 127) / 255) as u8,
                    ((px[0] as u32 * a + 127) / 255) as u8,
                    a as u8,
                ];
                let di = (((fy as usize + y) * sw as usize) + (fx as usize + x)) * 4;
                if def.ctl.blend == 0 {
                    canvas[di..di + 4].copy_from_slice(&src);
                } else {
                    let inv = 255 - a;
                    for k in 0..4 {
                        canvas[di + k] = (src[k] as u32 + canvas[di + k] as u32 * inv / 255)
                            .min(255) as u8;
                    }
                }
            }
        }

        let (scaled, _dw, _dh) = box_down(&canvas, sw, sh, target);
        out_frames.push(scaled);
        let den = if def.ctl.delay_den == 0 {
            100
        } else {
            def.ctl.delay_den as u32
        };
        let ms = if def.ctl.delay_num == 0 {
            100
        } else {
            (def.ctl.delay_num as u32 * 1000 / den).clamp(20, 1000)
        };
        delays.push(ms);

        match def.ctl.dispose {
            1 => clear_rect(&mut canvas, sw, fx, fy, fw, fh),
            2 => {
                if let Some(s) = saved {
                    restore_rect(&mut canvas, sw, fx, fy, fw, fh, &s);
                }
            }
            _ => {}
        }

        let bytes: usize = out_frames.iter().map(|f| f.len()).sum();
        if bytes > 128 * 1024 * 1024 {
            break;
        }
    }

    if out_frames.is_empty() {
        return Err("APNG 没有可解码的帧".into());
    }
    let has_alpha = out_frames.iter().any(|f| crate::simd::has_non_opaque_px(f));
    Ok(Anim {
        frames: out_frames,
        delays,
        loops: plays,
        width: ow,
        height: oh,
        disp_w: sw,
        disp_h: sh,
        has_alpha,
    })
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .read_to_end(&mut out)
        .map_err(|e| format!("APNG zlib 解压失败: {e}"))?;
    Ok(out)
}

fn unfilter(data: &[u8], w: u32, h: u32, bpp: usize) -> Result<Vec<u8>, String> {
    let stride = w as usize * bpp;
    let need = (stride + 1) * h as usize;
    if data.len() < need {
        return Err("APNG 像素数据不足".into());
    }
    let mut out = vec![0u8; stride * h as usize];
    for y in 0..h as usize {
        let ft = data[y * (stride + 1)];
        let src = &data[y * (stride + 1) + 1..y * (stride + 1) + 1 + stride];
        let o = y * stride;
        for x in 0..stride {
            let a = if x >= bpp { out[o + x - bpp] } else { 0 };
            let b = if y > 0 { out[o - stride + x] } else { 0 };
            let c = if y > 0 && x >= bpp {
                out[o - stride + x - bpp]
            } else {
                0
            };
            let v = match ft {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add(((a as u16 + b as u16) / 2) as u8),
                4 => src[x].wrapping_add(paeth(a, b, c)),
                _ => return Err("APNG 滤波类型不支持".into()),
            };
            out[o + x] = v;
        }
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn pixel(s: &[u8], color: u8, pal: &[[u8; 4]]) -> [u8; 4] {
    match color {
        0 => [s[0], s[0], s[0], 255],
        2 => [s[0], s[1], s[2], 255],
        3 => pal.get(s[0] as usize).copied().unwrap_or([0, 0, 0, 255]),
        4 => [s[0], s[0], s[0], s[1]],
        6 => [s[0], s[1], s[2], s[3]],
        _ => [0, 0, 0, 255],
    }
}

fn copy_rect(canvas: &[u8], sw: u32, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (((y + row) * sw + x) * 4) as usize;
        out.extend_from_slice(&canvas[start..start + (w * 4) as usize]);
    }
    out
}

fn restore_rect(canvas: &mut [u8], sw: u32, x: u32, y: u32, w: u32, h: u32, src: &[u8]) {
    for row in 0..h {
        let start = (((y + row) * sw + x) * 4) as usize;
        canvas[start..start + (w * 4) as usize]
            .copy_from_slice(&src[(row * w * 4) as usize..((row + 1) * w * 4) as usize]);
    }
}

fn clear_rect(canvas: &mut [u8], sw: u32, x: u32, y: u32, w: u32, h: u32) {
    for row in 0..h {
        let start = (((y + row) * sw + x) * 4) as usize;
        canvas[start..start + (w * 4) as usize].fill(0);
    }
}

fn scaled_dims(sw: u32, sh: u32, target: u32) -> (u32, u32) {
    if sw.max(sh) <= target {
        return (sw, sh);
    }
    let scale = target as f64 / sw.max(sh) as f64;
    (
        ((sw as f64 * scale).round() as u32).max(1),
        ((sh as f64 * scale).round() as u32).max(1),
    )
}

// ---------------------------------------------------------------------------
// 流式 APNG 解码：按顺序读 chunk，逐帧解压/合成，源文件不整体读入内存。

fn read_chunk_header(r: &mut impl Read) -> Result<Option<(u32, [u8; 4])>, String> {
    let mut first = [0u8; 1];
    match r.read(&mut first) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) => return Err(format!("读取 PNG 失败: {e}")),
    }
    let mut rest = [0u8; 7];
    r.read_exact(&mut rest).map_err(|_| "PNG 数据提前结束".to_string())?;
    let len = u32::from_be_bytes([first[0], rest[0], rest[1], rest[2]]);
    let typ = [rest[3], rest[4], rest[5], rest[6]];
    Ok(Some((len, typ)))
}

fn read_exact_n(r: &mut impl Read, len: u32) -> Result<Vec<u8>, String> {
    let mut v = vec![0u8; len as usize];
    r.read_exact(&mut v).map_err(|_| "PNG 数据提前结束".to_string())?;
    Ok(v)
}

fn skip_n(r: &mut impl Read, mut n: u64) -> Result<(), String> {
    let mut scratch = [0u8; 8192];
    while n > 0 {
        let take = n.min(scratch.len() as u64) as usize;
        r.read_exact(&mut scratch[..take]).map_err(|_| "PNG 数据提前结束".to_string())?;
        n -= take as u64;
    }
    Ok(())
}

fn skip_body_crc(r: &mut impl Read, len: u32) -> Result<(), String> {
    skip_n(r, len as u64 + 4)
}

struct ApngInfo {
    width: u32,
    height: u32,
    ow: u32,
    oh: u32,
    loops: u16,
    delays: Vec<u32>,
    has_alpha: bool,
}

#[allow(clippy::while_let_loop)]
fn scan_apng_info(path: &Path, max_side: u32) -> Result<ApngInfo, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("读取 PNG 失败: {e}"))?;
    let mut sig = [0u8; 8];
    f.read_exact(&mut sig).map_err(|_| "PNG 数据提前结束".to_string())?;
    if sig != [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return Err("不是 PNG".into());
    }
    let mut ihdr: Option<Ihdr> = None;
    let mut actl_frames: Option<u32> = None;
    let mut delays = Vec::new();
    let mut loops = 0u16;
    let mut has_trns = false;
    let mut saw_actl = false;
    loop {
        let Some((len, typ)) = read_chunk_header(&mut f)? else { break };
        match &typ {
            b"IHDR" => {
                if len < 13 { return Err("PNG IHDR 无效".into()); }
                let b = read_exact_n(&mut f, len)?;
                skip_n(&mut f, 4)?;
                if b.len() >= 13 {
                    ihdr = Some(Ihdr {
                        width: be32(&b[0..4]),
                        height: be32(&b[4..8]),
                        depth: b[8],
                        color: b[9],
                        interlace: b[12],
                    });
                }
            }
            b"acTL" => {
                if len >= 8 {
                    let b = read_exact_n(&mut f, len)?;
                    skip_n(&mut f, 4)?;
                    actl_frames = Some(be32(&b[0..4]));
                    let plays = be32(&b[4..8]).min(u16::MAX as u32) as u16;
                    loops = plays;
                    saw_actl = true;
                } else {
                    skip_body_crc(&mut f, len)?;
                }
            }
            b"tRNS" => {
                has_trns = true;
                skip_body_crc(&mut f, len)?;
            }
            b"fcTL" => {
                if len >= 26 {
                    let b = read_exact_n(&mut f, len)?;
                    skip_n(&mut f, 4)?;
                    let delay_num = u16::from_be_bytes([b[20], b[21]]);
                    let delay_den = u16::from_be_bytes([b[22], b[23]]);
                    let den = if delay_den == 0 { 100 } else { delay_den as u32 };
                    let ms = if delay_num == 0 {
                        100
                    } else {
                        (delay_num as u32 * 1000 / den).clamp(20, 1000)
                    };
                    delays.push(ms);
                } else {
                    skip_body_crc(&mut f, len)?;
                }
            }
            b"IEND" => break,
            _ => skip_body_crc(&mut f, len)?,
        }
    }
    let Some(h) = ihdr else { return Err("PNG 缺少 IHDR".into()); };
    if !saw_actl || delays.is_empty() {
        return Err("不是 APNG".into());
    }
    if h.depth != 8 || h.interlace != 0 {
        return Err("APNG 只支持 8bit 非隔行".into());
    }
    if !matches!(h.color, 0 | 2 | 3 | 4 | 6) {
        return Err("APNG 颜色类型不支持".into());
    }
    if h.width == 0 || h.height == 0 || h.width as u64 * h.height as u64 > 16_000_000 {
        return Err("APNG 尺寸过大".into());
    }
    let max_frames = actl_frames.unwrap_or(delays.len() as u32).clamp(1, 4096) as usize;
    delays.truncate(max_frames.min(delays.len()));
    let target = max_side.max(64);
    let (ow, oh) = scaled_dims(h.width, h.height, target);
    Ok(ApngInfo {
        width: h.width,
        height: h.height,
        ow,
        oh,
        loops,
        delays,
        has_alpha: matches!(h.color, 4 | 6) || has_trns,
    })
}

pub struct ApngDecoder {
    path: std::path::PathBuf,
    max_side: u32,
    meta: AnimMeta,
    r: std::io::BufReader<std::fs::File>,
    width: u32,
    height: u32,
    color: u8,
    bpp: usize,
    palette: Vec<[u8; 4]>,
    canvas: Vec<u8>,
    pending: Option<Fctl>,
    next_ctl: Option<Fctl>,
    compressed: Vec<u8>,
    done: bool,
    started: bool,
}

impl ApngDecoder {
    pub fn open(path: &Path, max_side: u32) -> Result<Self, String> {
        let info = scan_apng_info(path, max_side)?;
        let f = std::fs::File::open(path).map_err(|e| format!("读取 PNG 失败: {e}"))?;
        let r = std::io::BufReader::with_capacity(64 * 1024, f);
        let meta = AnimMeta {
            delays: info.delays,
            loops: info.loops,
            width: info.ow,
            height: info.oh,
            disp_w: info.width,
            disp_h: info.height,
            has_alpha: info.has_alpha,
            total: 0,
        };
        let mut d = Self {
            path: path.to_path_buf(),
            max_side,
            meta,
            r,
            width: 0,
            height: 0,
            color: 0,
            bpp: 0,
            palette: Vec::new(),
            canvas: Vec::new(),
            pending: None,
            next_ctl: None,
            compressed: Vec::new(),
            done: false,
            started: false,
        };
        d.meta.total = d.meta.delays.len() as u32;
        Ok(d)
    }

    pub fn meta(&self) -> AnimMeta {
        self.meta.clone()
    }

    pub fn reset(&mut self) -> Result<(), String> {
        *self = Self::open(&self.path, self.max_side)?;
        Ok(())
    }

    fn finish(&mut self, ctl: Fctl) -> Result<AnimFrame, String> {
        let fw = ctl.width;
        let fh = ctl.height;
        let fx = ctl.x;
        let fy = ctl.y;
        if fw == 0
            || fh == 0
            || fx as u64 + fw as u64 > self.width as u64
            || fy as u64 + fh as u64 > self.height as u64
        {
            return Err("APNG 帧越界".into());
        }
        let raw = inflate(&self.compressed)?;
        let pixels = unfilter(&raw, fw, fh, self.bpp)?;
        let saved = if ctl.dispose == 2 {
            Some(copy_rect(&self.canvas, self.width, fx, fy, fw, fh))
        } else {
            None
        };
        for y in 0..fh as usize {
            for x in 0..fw as usize {
                let si = (y * fw as usize + x) * self.bpp;
                let px = pixel(&pixels[si..si + self.bpp], self.color, &self.palette);
                let a = px[3] as u32;
                let src = [
                    ((px[2] as u32 * a + 127) / 255) as u8,
                    ((px[1] as u32 * a + 127) / 255) as u8,
                    ((px[0] as u32 * a + 127) / 255) as u8,
                    a as u8,
                ];
                let di = (((fy as usize + y) * self.width as usize) + (fx as usize + x)) * 4;
                if ctl.blend == 0 {
                    self.canvas[di..di + 4].copy_from_slice(&src);
                } else {
                    let inv = 255 - a;
                    for k in 0..4 {
                        self.canvas[di + k] = (src[k] as u32
                            + self.canvas[di + k] as u32 * inv / 255)
                            .min(255) as u8;
                    }
                }
            }
        }
        let (scaled, ow, oh) = box_down(&self.canvas, self.width, self.height, self.max_side.max(64));
        let has_alpha = crate::simd::has_non_opaque_px(&scaled);
        let den = if ctl.delay_den == 0 { 100 } else { ctl.delay_den as u32 };
        let ms = if ctl.delay_num == 0 {
            100
        } else {
            (ctl.delay_num as u32 * 1000 / den).clamp(20, 1000)
        };
        match ctl.dispose {
            1 => clear_rect(&mut self.canvas, self.width, fx, fy, fw, fh),
            2 => {
                if let Some(s) = saved {
                    restore_rect(&mut self.canvas, self.width, fx, fy, fw, fh, &s);
                }
            }
            _ => {}
        }
        Ok(AnimFrame {
            pixels: scaled,
            width: ow,
            height: oh,
            delay: ms,
            has_alpha,
        })
    }

    pub fn next_frame(&mut self) -> Result<Option<AnimFrame>, String> {
        if self.done {
            return Ok(None);
        }
        if !self.started {
            self.started = true;
            let mut sig = [0u8; 8];
            self.r
                .read_exact(&mut sig)
                .map_err(|_| "PNG 数据提前结束".to_string())?;
            if sig != [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
                return Err("不是 PNG".into());
            }
        }
        loop {
            if let Some(ctl) = self.next_ctl.take() {
                self.pending = Some(ctl);
                self.compressed.clear();
            }
            let Some((len, typ)) = read_chunk_header(&mut self.r)? else {
                if let Some(prev) = self.pending.take() {
                    if !self.compressed.is_empty() {
                        self.done = true;
                        return Ok(Some(self.finish(prev)?));
                    }
                }
                self.done = true;
                return Ok(None);
            };
            match &typ {
                b"IHDR" => {
                    let b = read_exact_n(&mut self.r, len)?;
                    skip_n(&mut self.r, 4)?;
                    if b.len() < 13 {
                        return Err("PNG IHDR 无效".into());
                    }
                    let h = Ihdr {
                        width: be32(&b[0..4]),
                        height: be32(&b[4..8]),
                        depth: b[8],
                        color: b[9],
                        interlace: b[12],
                    };
                    if h.depth != 8 || h.interlace != 0 {
                        return Err("APNG 只支持 8bit 非隔行".into());
                    }
                    self.width = h.width;
                    self.height = h.height;
                    self.color = h.color;
                    self.bpp = match h.color {
                        0 => 1,
                        2 => 3,
                        3 => 1,
                        4 => 2,
                        6 => 4,
                        _ => return Err("APNG 颜色类型不支持".into()),
                    };
                    self.canvas = vec![0u8; (self.width as usize * self.height as usize * 4).max(4)];
                }
                b"PLTE" => {
                    let b = read_exact_n(&mut self.r, len)?;
                    skip_n(&mut self.r, 4)?;
                    self.palette.clear();
                    for c in b.as_chunks::<3>().0 {
                        self.palette.push([c[0], c[1], c[2], 255]);
                    }
                }
                b"tRNS" => {
                    let b = read_exact_n(&mut self.r, len)?;
                    skip_n(&mut self.r, 4)?;
                    if self.color == 3 {
                        for (i, a) in b.iter().enumerate() {
                            if let Some(e) = self.palette.get_mut(i) {
                                e[3] = *a;
                            }
                        }
                    }
                }
                b"fcTL" => {
                    let b = read_exact_n(&mut self.r, len)?;
                    skip_n(&mut self.r, 4)?;
                    if b.len() < 26 {
                        continue;
                    }
                    let ctl = Fctl {
                        width: be32(&b[4..8]),
                        height: be32(&b[8..12]),
                        x: be32(&b[12..16]),
                        y: be32(&b[16..20]),
                        delay_num: u16::from_be_bytes([b[20], b[21]]),
                        delay_den: u16::from_be_bytes([b[22], b[23]]),
                        dispose: b[24],
                        blend: b[25],
                    };
                    let mut out = None;
                    if let Some(prev) = self.pending.take() {
                        if !self.compressed.is_empty() {
                            out = Some(self.finish(prev)?);
                        }
                    }
                    self.pending = Some(ctl);
                    self.compressed.clear();
                    if let Some(f) = out {
                        return Ok(Some(f));
                    }
                }
                b"IDAT" => {
                    if self.pending.is_some() {
                        let b = read_exact_n(&mut self.r, len)?;
                        skip_n(&mut self.r, 4)?;
                        self.compressed.extend_from_slice(&b);
                    } else {
                        skip_body_crc(&mut self.r, len)?;
                    }
                }
                b"fdAT" if self.pending.is_some() && len > 4 => {
                    let b = read_exact_n(&mut self.r, len)?;
                    skip_n(&mut self.r, 4)?;
                    self.compressed.extend_from_slice(&b[4..]);
                }
                b"IEND" => {
                    skip_body_crc(&mut self.r, len)?;
                    self.done = true;
                    if let Some(prev) = self.pending.take() {
                        if !self.compressed.is_empty() {
                            return Ok(Some(self.finish(prev)?));
                        }
                    }
                    return Ok(None);
                }
                _ => skip_body_crc(&mut self.r, len)?,
            }
        }
    }
}
