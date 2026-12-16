//! 最小 GIF 动画解码器：解析调色板/LZW，按 disposal 合成帧。
//!
//! 只在主解码线程调用；输出预乘 BGRA，和 WIC 管线保持一致。

use std::path::Path;

pub struct Anim {
    pub frames: Vec<Vec<u8>>,
    pub delays: Vec<u32>,
    pub loops: u16,
    pub width: u32,
    pub height: u32,
    pub disp_w: u32,
    pub disp_h: u32,
    pub has_alpha: bool,
}

struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let v = *self.d.get(self.p).ok_or("GIF 数据提前结束")?;
        self.p += 1;
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let a = self.byte()? as u16;
        let b = self.byte()? as u16;
        Ok(a | b << 8)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.p + n;
        if end > self.d.len() {
            return Err("GIF 数据提前结束".into());
        }
        let s = &self.d[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn sub_blocks(&mut self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            let n = self.byte()? as usize;
            if n == 0 {
                break;
            }
            out.extend_from_slice(self.take(n)?);
        }
        Ok(out)
    }
    fn skip_sub_blocks(&mut self) -> Result<(), String> {
        loop {
            let n = self.byte()? as usize;
            if n == 0 {
                return Ok(());
            }
            self.take(n)?;
        }
    }
}

fn palette(rd: &mut Rd, n: usize) -> Result<Vec<[u8; 3]>, String> {
    let b = rd.take(n * 3)?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push([b[i * 3], b[i * 3 + 1], b[i * 3 + 2]]);
    }
    Ok(out)
}

fn lzw(data: &[u8], min: u8, need: usize) -> Vec<u8> {
    let min = min.clamp(2, 8);
    let clear = 1usize << min;
    let end = clear + 1;
    let mut dict: Vec<Vec<u8>> = (0..clear)
        .map(|i| vec![i as u8])
        .chain(std::iter::once(Vec::new()))
        .chain(std::iter::once(Vec::new()))
        .collect();
    let mut size = min as usize + 1;
    let mut prev: Option<Vec<u8>> = None;
    let mut out = Vec::with_capacity(need.min(4 * 1024 * 1024));
    let mut bitpos = 0usize;
    let total_bits = data.len() * 8;

    let read = |bitpos: &mut usize, size: usize| -> Option<usize> {
        if *bitpos + size > total_bits {
            return None;
        }
        let mut v = 0usize;
        for i in 0..size {
            let p = *bitpos + i;
            let bit = (data[p / 8] >> (p % 8)) & 1;
            v |= (bit as usize) << i;
        }
        *bitpos += size;
        Some(v)
    };

    while bitpos + size <= total_bits {
        let Some(code) = read(&mut bitpos, size) else { break };
        if code == clear {
            dict.truncate(clear + 2);
            size = min as usize + 1;
            prev = None;
            continue;
        }
        if code == end {
            break;
        }
        let entry = if code < dict.len() {
            dict[code].clone()
        } else if code == dict.len() {
            match &prev {
                Some(p) if !p.is_empty() => {
                    let mut e = p.clone();
                    e.push(p[0]);
                    e
                }
                _ => break,
            }
        } else {
            break;
        };
        out.extend_from_slice(&entry);
        if let Some(p) = &prev {
            let mut ne = p.clone();
            if let Some(&first) = entry.first() {
                ne.push(first);
            }
            if dict.len() < 4096 {
                dict.push(ne);
                if dict.len() == (1usize << size) && size < 12 {
                    size += 1;
                }
            }
        }
        prev = Some(entry);
        if out.len() >= need {
            break;
        }
    }
    out.truncate(need);
    out
}

pub(crate) fn box_down(src: &[u8], w: u32, h: u32, target: u32) -> (Vec<u8>, u32, u32) {
    if w.max(h) <= target || w == 0 || h == 0 {
        return (src.to_vec(), w, h);
    }
    let scale = target as f64 / w.max(h) as f64;
    let dw = ((w as f64 * scale).round() as u32).max(1);
    let dh = ((h as f64 * scale).round() as u32).max(1);
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    for dy in 0..dh {
        let y0 = (dy as u64 * h as u64 / dh as u64) as u32;
        let y1 = (((dy + 1) as u64 * h as u64 / dh as u64) as u32).max(y0 + 1);
        for dx in 0..dw {
            let x0 = (dx as u64 * w as u64 / dw as u64) as u32;
            let x1 = (((dx + 1) as u64 * w as u64 / dw as u64) as u32).max(x0 + 1);
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let si = ((y * w + x) * 4) as usize;
                    acc[0] += src[si] as u32;
                    acc[1] += src[si + 1] as u32;
                    acc[2] += src[si + 2] as u32;
                    acc[3] += src[si + 3] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let di = ((dy * dw + dx) * 4) as usize;
            dst[di] = (acc[0] / n) as u8;
            dst[di + 1] = (acc[1] / n) as u8;
            dst[di + 2] = (acc[2] / n) as u8;
            dst[di + 3] = (acc[3] / n) as u8;
        }
    }
    (dst, dw, dh)
}

pub fn decode(path: &Path, max_side: u32) -> Result<Anim, String> {
    let data = std::fs::read(path).map_err(|e| format!("读取 GIF 失败: {e}"))?;
    let mut rd = Rd { d: &data, p: 0 };
    let sig = rd.take(6)?;
    if sig != b"GIF87a" && sig != b"GIF89a" {
        return Err("不是 GIF".into());
    }
    let sw = rd.u16()? as u32;
    let sh = rd.u16()? as u32;
    let packed = rd.byte()?;
    let _bg = rd.byte()?;
    let _aspect = rd.byte()?;
    if sw == 0 || sh == 0 || sw as u64 * sh as u64 > 16_000_000 {
        return Err("GIF 尺寸过大".into());
    }
    let global = if packed & 0x80 != 0 {
        palette(&mut rd, 2usize << (packed & 7))?
    } else {
        Vec::new()
    };

    let mut canvas = vec![0u8; (sw * sh * 4) as usize];
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut delays: Vec<u32> = Vec::new();
    let mut loops: u16 = 1;
    let target = max_side.max(64);
    let (ow, oh) = scaled_dims(sw, sh, target);

    // graphic control extension
    let mut disposal = 0u8;
    let mut delay_cs = 0u16;
    let mut transparent = false;
    let mut trans_idx = 0u8;

    while let Ok(marker) = rd.byte() {
        match marker {
            0x3B => break,
            0x21 => {
                let label = rd.byte()?;
                match label {
                    0xF9 => {
                        let n = rd.byte()? as usize;
                        if n >= 4 {
                            let p = rd.take(n)?;
                            let g = p[0];
                            disposal = (g >> 2) & 7;
                            transparent = g & 1 != 0;
                            delay_cs = u16::from_le_bytes([p[1], p[2]]);
                            trans_idx = p[3];
                        } else {
                            rd.take(n)?;
                        }
                        rd.skip_sub_blocks()?;
                    }
                    0xFF => {
                        let n = rd.byte()? as usize;
                        let id = rd.take(n)?;
                        let sub = rd.sub_blocks()?;
                        if (id == b"NETSCAPE2.0" || id == b"ANIMEXTS1.0")
                            && sub.len() >= 3
                            && sub[0] == 1
                        {
                            loops = u16::from_le_bytes([sub[1], sub[2]]);
                        }
                    }
                    _ => {
                        rd.skip_sub_blocks()?;
                    }
                }
            }
            0x2C => {
                let left = rd.u16()? as u32;
                let top = rd.u16()? as u32;
                let fw = rd.u16()? as u32;
                let fh = rd.u16()? as u32;
                let ip = rd.byte()?;
                let local = if ip & 0x80 != 0 {
                    palette(&mut rd, 2usize << (ip & 7))?
                } else {
                    Vec::new()
                };
                let min = rd.byte()?;
                let raw = rd.sub_blocks()?;
                let indices = lzw(&raw, min, (fw * fh) as usize);
                if indices.len() < (fw * fh) as usize {
                    break;
                }
                let pal = if local.is_empty() { &global } else { &local };
                if pal.is_empty() {
                    break;
                }
                let before = if disposal == 3 { Some(canvas.clone()) } else { None };

                let interlaced = ip & 0x40 != 0;
                let mut rows: Vec<u32> = Vec::with_capacity(fh as usize);
                if interlaced {
                    for start in [0u32, 4, 2, 1] {
                        let step = match start {
                            0 => 8,
                            4 => 8,
                            2 => 4,
                            _ => 2,
                        };
                        let mut y = start;
                        while y < fh {
                            rows.push(y);
                            y += step;
                        }
                    }
                } else {
                    rows.extend(0..fh);
                }

                for (ri, y) in rows.iter().enumerate() {
                    let cy = top + *y;
                    if cy >= sh {
                        continue;
                    }
                    for x in 0..fw {
                        let cx = left + x;
                        if cx >= sw {
                            continue;
                        }
                        let idx = indices[(ri as u32 * fw + x) as usize] as usize;
                        if transparent && idx as u8 == trans_idx {
                            continue;
                        }
                        let c = pal.get(idx).copied().unwrap_or([0, 0, 0]);
                        let di = ((cy * sw + cx) * 4) as usize;
                        canvas[di] = c[2];
                        canvas[di + 1] = c[1];
                        canvas[di + 2] = c[0];
                        canvas[di + 3] = 255;
                    }
                }

                let (out, _dw, _dh) = box_down(&canvas, sw, sh, target);
                frames.push(out);
                let ms = if delay_cs == 0 { 100 } else { (delay_cs as u32 * 10).clamp(20, 1000) };
                delays.push(ms);
                if frames.len() >= 512 {
                    break;
                }

                match disposal {
                    2 => {
                        for y in top..(top + fh).min(sh) {
                            for x in left..(left + fw).min(sw) {
                                let di = ((y * sw + x) * 4) as usize;
                                canvas[di..di + 4].fill(0);
                            }
                        }
                    }
                    3 => {
                        if let Some(b) = before {
                            canvas = b;
                        }
                    }
                    _ => {}
                }
                disposal = 0;
                delay_cs = 0;
                transparent = false;
            }
            _ => break,
        }
        if frames.len() >= 512 {
            break;
        }
        let bytes: usize = frames.iter().map(|f| f.len()).sum();
        if bytes > 128 * 1024 * 1024 {
            break;
        }
    }

    if frames.is_empty() {
        return Err("GIF 没有可解码的帧".into());
    }
    // 透明区域可能来自初始画布或 disposal 清除，光看源像素会漏判
    let has_alpha = frames.iter().any(|f| crate::simd::has_non_opaque_px(f));
    Ok(Anim {
        frames,
        delays,
        loops,
        width: ow,
        height: oh,
        disp_w: sw,
        disp_h: sh,
        has_alpha,
    })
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
// 流式 GIF 解码：打开时只解析元数据与首帧，其余帧由后台按需顺序产出。

#[derive(Clone)]
pub struct AnimMeta {
    pub delays: Vec<u32>,
    pub loops: u16,
    pub width: u32,
    pub height: u32,
    pub disp_w: u32,
    pub disp_h: u32,
    pub has_alpha: bool,
    pub total: u32,
}

pub struct AnimFrame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub delay: u32,
    pub has_alpha: bool,
}

use std::fs::File;
use std::io::{BufReader, Read};

struct BR {
    r: BufReader<File>,
}

impl BR {
    fn open(path: &Path) -> Result<Self, String> {
        let f = File::open(path).map_err(|e| format!("读取 GIF 失败: {e}"))?;
        Ok(Self { r: BufReader::with_capacity(64 * 1024, f) })
    }
    fn byte(&mut self) -> Result<u8, String> {
        let mut b = [0u8; 1];
        self.r.read_exact(&mut b).map_err(|_| "GIF 数据提前结束".to_string())?;
        Ok(b[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let a = self.byte()? as u16;
        let b = self.byte()? as u16;
        Ok(a | b << 8)
    }
    fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut v = vec![0u8; n];
        self.r.read_exact(&mut v).map_err(|_| "GIF 数据提前结束".to_string())?;
        Ok(v)
    }
    fn skip(&mut self, mut n: usize) -> Result<(), String> {
        let mut scratch = [0u8; 8192];
        while n > 0 {
            let take = n.min(scratch.len());
            self.r.read_exact(&mut scratch[..take]).map_err(|_| "GIF 数据提前结束".to_string())?;
            n -= take;
        }
        Ok(())
    }
    fn sub_blocks(&mut self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            let n = self.byte()? as usize;
            if n == 0 { break; }
            let mut chunk = vec![0u8; n];
            self.r.read_exact(&mut chunk).map_err(|_| "GIF 数据提前结束".to_string())?;
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }
    fn skip_sub_blocks(&mut self) -> Result<(), String> {
        loop {
            let n = self.byte()? as usize;
            if n == 0 { return Ok(()); }
            self.skip(n)?;
        }
    }
}

fn read_palette(br: &mut BR, n: usize) -> Result<Vec<[u8; 3]>, String> {
    let b = br.take(n * 3)?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push([b[i * 3], b[i * 3 + 1], b[i * 3 + 2]]);
    }
    Ok(out)
}

struct GifInfo {
    sw: u32,
    sh: u32,
    ow: u32,
    oh: u32,
    loops: u16,
    delays: Vec<u32>,
    has_alpha: bool,
}

#[allow(clippy::while_let_loop)]
fn scan_gif_info(path: &Path, max_side: u32) -> Result<GifInfo, String> {
    let mut br = BR::open(path)?;
    let sig = br.take(6)?;
    if sig != b"GIF87a" && sig != b"GIF89a" {
        return Err("不是 GIF".into());
    }
    let sw = br.u16()? as u32;
    let sh = br.u16()? as u32;
    let packed = br.byte()?;
    let _bg = br.byte()?;
    let _aspect = br.byte()?;
    if sw == 0 || sh == 0 || sw as u64 * sh as u64 > 16_000_000 {
        return Err("GIF 尺寸过大".into());
    }
    if packed & 0x80 != 0 {
        br.skip(3 * (2usize << (packed & 7)))?;
    }
    let mut loops: u16 = 1;
    let mut delays = Vec::new();
    let mut delay_cs = 0u16;
    let mut transparent = false;
    let mut has_alpha = false;
    let mut frames = 0usize;

    loop {
        let Ok(marker) = br.byte() else { break };
        match marker {
            0x3B => break,
            0x21 => {
                let label = br.byte()?;
                match label {
                    0xF9 => {
                        let n = br.byte()? as usize;
                        if n >= 4 {
                            let p = br.take(n)?;
                            let g = p[0];
                            transparent = g & 1 != 0;
                            delay_cs = u16::from_le_bytes([p[1], p[2]]);
                        } else {
                            br.skip(n)?;
                        }
                        br.skip_sub_blocks()?;
                    }
                    0xFF => {
                        let n = br.byte()? as usize;
                        let id = br.take(n)?;
                        let sub = br.sub_blocks()?;
                        if (id == b"NETSCAPE2.0" || id == b"ANIMEXTS1.0")
                            && sub.len() >= 3
                            && sub[0] == 1
                        {
                            loops = u16::from_le_bytes([sub[1], sub[2]]);
                        }
                    }
                    _ => br.skip_sub_blocks()?,
                }
            }
            0x2C => {
                let _left = br.u16()?;
                let _top = br.u16()?;
                let _fw = br.u16()?;
                let _fh = br.u16()?;
                let ip = br.byte()?;
                if ip & 0x80 != 0 {
                    br.skip(3 * (2usize << (ip & 7)))?;
                }
                let _min = br.byte()?;
                br.skip_sub_blocks()?;
                let ms = if delay_cs == 0 { 100 } else { (delay_cs as u32 * 10).clamp(20, 1000) };
                delays.push(ms);
                has_alpha |= transparent;
                frames += 1;
                delay_cs = 0;
                transparent = false;
                if frames >= 4096 {
                    break;
                }
            }
            _ => break,
        }
    }
    if delays.is_empty() {
        return Err("GIF 没有可解码的帧".into());
    }
    let (ow, oh) = scaled_dims(sw, sh, max_side.max(64));
    Ok(GifInfo { sw, sh, ow, oh, loops, delays, has_alpha })
}

struct GifInner {
    br: BR,
    sw: u32,
    sh: u32,
    global: Vec<[u8; 3]>,
    canvas: Vec<u8>,
    disposal: u8,
    delay_cs: u16,
    transparent: bool,
    trans_idx: u8,
    done: bool,
}

impl GifInner {
    fn open(path: &Path) -> Result<Self, String> {
        let mut br = BR::open(path)?;
        let sig = br.take(6)?;
        if sig != b"GIF87a" && sig != b"GIF89a" {
            return Err("不是 GIF".into());
        }
        let sw = br.u16()? as u32;
        let sh = br.u16()? as u32;
        let packed = br.byte()?;
        let _bg = br.byte()?;
        let _aspect = br.byte()?;
        let global = if packed & 0x80 != 0 {
            read_palette(&mut br, 2usize << (packed & 7))?
        } else {
            Vec::new()
        };
        Ok(Self {
            br,
            sw,
            sh,
            global,
            canvas: vec![0u8; (sw * sh * 4) as usize],
            disposal: 0,
            delay_cs: 0,
            transparent: false,
            trans_idx: 0,
            done: false,
        })
    }

    fn next(&mut self, target: u32) -> Result<Option<AnimFrame>, String> {
        if self.done {
            return Ok(None);
        }
        loop {
            let marker = match self.br.byte() {
                Ok(m) => m,
                Err(_) => {
                    self.done = true;
                    return Ok(None);
                }
            };
            match marker {
                0x3B => {
                    self.done = true;
                    return Ok(None);
                }
                0x21 => {
                    let label = self.br.byte()?;
                    match label {
                        0xF9 => {
                            let n = self.br.byte()? as usize;
                            if n >= 4 {
                                let p = self.br.take(n)?;
                                let g = p[0];
                                self.disposal = (g >> 2) & 7;
                                self.transparent = g & 1 != 0;
                                self.delay_cs = u16::from_le_bytes([p[1], p[2]]);
                                self.trans_idx = p[3];
                            } else {
                                self.br.skip(n)?;
                            }
                            self.br.skip_sub_blocks()?;
                        }
                        0xFF => {
                            let n = self.br.byte()? as usize;
                            self.br.take(n)?;
                            self.br.sub_blocks()?;
                        }
                        _ => self.br.skip_sub_blocks()?,
                    }
                }
                0x2C => {
                    let left = self.br.u16()? as u32;
                    let top = self.br.u16()? as u32;
                    let fw = self.br.u16()? as u32;
                    let fh = self.br.u16()? as u32;
                    let ip = self.br.byte()?;
                    let local = if ip & 0x80 != 0 {
                        read_palette(&mut self.br, 2usize << (ip & 7))?
                    } else {
                        Vec::new()
                    };
                    let min = self.br.byte()?;
                    let raw = self.br.sub_blocks()?;
                    let indices = lzw(&raw, min, (fw * fh) as usize);
                    if indices.len() < (fw * fh) as usize {
                        self.done = true;
                        return Ok(None);
                    }
                    let pal = if local.is_empty() { &self.global } else { &local };
                    if pal.is_empty() {
                        self.done = true;
                        return Ok(None);
                    }
                    let before = if self.disposal == 3 { Some(self.canvas.clone()) } else { None };
                    let interlaced = ip & 0x40 != 0;
                    let mut rows: Vec<u32> = Vec::with_capacity(fh as usize);
                    if interlaced {
                        for start in [0u32, 4, 2, 1] {
                            let step = match start { 0 => 8, 4 => 8, 2 => 4, _ => 2 };
                            let mut y = start;
                            while y < fh { rows.push(y); y += step; }
                        }
                    } else {
                        rows.extend(0..fh);
                    }
                    for (ri, y) in rows.iter().enumerate() {
                        let cy = top + *y;
                        if cy >= self.sh { continue; }
                        for x in 0..fw {
                            let cx = left + x;
                            if cx >= self.sw { continue; }
                            let idx = indices[(ri as u32 * fw + x) as usize] as usize;
                            if self.transparent && idx as u8 == self.trans_idx { continue; }
                            let c = pal.get(idx).copied().unwrap_or([0, 0, 0]);
                            let di = ((cy * self.sw + cx) * 4) as usize;
                            self.canvas[di] = c[2];
                            self.canvas[di + 1] = c[1];
                            self.canvas[di + 2] = c[0];
                            self.canvas[di + 3] = 255;
                        }
                    }
                    let (out, ow, oh) = box_down(&self.canvas, self.sw, self.sh, target);
                    let ms = if self.delay_cs == 0 {
                        100
                    } else {
                        (self.delay_cs as u32 * 10).clamp(20, 1000)
                    };
                    let has_alpha = crate::simd::has_non_opaque_px(&out);
                    match self.disposal {
                        2 => {
                            for y in top..(top + fh).min(self.sh) {
                                for x in left..(left + fw).min(self.sw) {
                                    let di = ((y * self.sw + x) * 4) as usize;
                                    self.canvas[di..di + 4].fill(0);
                                }
                            }
                        }
                        3 => {
                            if let Some(b) = before {
                                self.canvas = b;
                            }
                        }
                        _ => {}
                    }
                    self.disposal = 0;
                    self.delay_cs = 0;
                    self.transparent = false;
                    return Ok(Some(AnimFrame {
                        pixels: out,
                        width: ow,
                        height: oh,
                        delay: ms,
                        has_alpha,
                    }));
                }
                _ => {
                    self.done = true;
                    return Ok(None);
                }
            }
        }
    }
}

pub struct GifDecoder {
    path: std::path::PathBuf,
    max_side: u32,
    inner: GifInner,
    meta: AnimMeta,
    first_yielded: bool,
}

impl GifDecoder {
    pub fn open(path: &Path, max_side: u32) -> Result<Self, String> {
        let info = scan_gif_info(path, max_side)?;
        let inner = GifInner::open(path)?;
        let meta = AnimMeta {
            delays: info.delays,
            loops: info.loops,
            width: info.ow,
            height: info.oh,
            disp_w: info.sw,
            disp_h: info.sh,
            has_alpha: info.has_alpha,
            total: 0,
        };
        let mut d = Self {
            path: path.to_path_buf(),
            max_side,
            inner,
            meta,
            first_yielded: false,
        };
        d.meta.total = d.meta.delays.len() as u32;
        Ok(d)
    }

    pub fn meta(&self) -> AnimMeta {
        self.meta.clone()
    }

    pub fn next_frame(&mut self) -> Result<Option<AnimFrame>, String> {
        let f = self.inner.next(self.max_side.max(64))?;
        if f.is_some() {
            self.first_yielded = true;
        }
        Ok(f)
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.inner = GifInner::open(&self.path)?;
        self.first_yielded = false;
        Ok(())
    }
}
