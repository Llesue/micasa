//! CR2 内嵌 JPEG 预览提取。
//!
//! 只读 TIFF/CR2 容器里已经存在的 JPEG 预览，不解 RAW、不去马赛克。
//! 预览段可能很大（例如 5472×3648 的 1.6 MB JPEG），所以只 seek 读需要的区间。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const TAG_COMPRESSION: u16 = 0x0103;
const TAG_STRIP_OFFSETS: u16 = 0x0111;
const TAG_STRIP_COUNTS: u16 = 0x0117;
const TAG_SUB_IFDS: u16 = 0x014A;
const TAG_JPEG_OFFSET: u16 = 0x0201;
const TAG_JPEG_LENGTH: u16 = 0x0202;
const TAG_JPG_FROM_RAW: u16 = 0x002E;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_ICC_PROFILE: u16 = 0x8773;

/// CR2 文件扩展名。真正的结构校验由 TIFF 头完成。
pub fn is_cr2(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("cr2"))
        .unwrap_or(false)
}

struct Tiff {
    file: File,
    little: bool,
    len: u64,
}

impl Tiff {
    fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        let mut t = Self {
            file,
            little: true,
            len,
        };
        let mut head = [0u8; 8];
        t.seek(0).ok()?;
        t.file.read_exact(&mut head).ok()?;
        t.little = match (&head[0], &head[1]) {
            (b'I', b'I') => true,
            (b'M', b'M') => false,
            _ => return None,
        };
        if t.u16(&head[2..4]) != 42 {
            return None;
        }
        Some(t)
    }

    fn seek(&mut self, off: u64) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(off)).map(|_| ())
    }

    fn u16(&self, b: &[u8]) -> u16 {
        if self.little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    }

    fn u32(&self, b: &[u8]) -> u32 {
        if self.little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        }
    }

    fn first_ifd(&mut self) -> Option<u64> {
        let mut hdr = [0u8; 8];
        self.seek(0).ok()?;
        self.file.read_exact(&mut hdr).ok()?;
        let off = self.u32(&hdr[4..8]) as u64;
        (off > 0 && off + 2 <= self.len).then_some(off)
    }

    /// 读 IFD 里的一个条目，返回 (tag, 类型, 数量, 4 字节值域)。
    fn entry(&mut self, off: u64) -> Option<(u16, u16, u32, [u8; 4])> {
        let mut b = [0u8; 12];
        self.seek(off).ok()?;
        self.file.read_exact(&mut b).ok()?;
        Some((
            self.u16(&b[0..2]),
            self.u16(&b[2..4]),
            self.u32(&b[4..8]),
            [b[8], b[9], b[10], b[11]],
        ))
    }

    fn u32s(&mut self, typ: u16, count: u32, value: [u8; 4]) -> Option<Vec<u32>> {
        let size = match typ {
            3 => 2u64,
            4 => 4u64,
            _ => return None,
        };
        let total = size.checked_mul(count as u64)?;
        if total > 64 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; total as usize];
        if total <= 4 {
            buf.copy_from_slice(&value[..total as usize]);
        } else {
            let off = self.u32(&value) as u64;
            if off + total > self.len {
                return None;
            }
            self.seek(off).ok()?;
            self.file.read_exact(&mut buf).ok()?;
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let b = &buf[i * size as usize..];
            out.push(if typ == 3 {
                self.u16(b) as u32
            } else {
                self.u32(b)
            });
        }
        Some(out)
    }

    fn bytes(&mut self, off: u64, count: u64) -> Option<Vec<u8>> {
        if count == 0 || count > 128 * 1024 * 1024 || off.checked_add(count)? > self.len {
            return None;
        }
        let mut buf = vec![0u8; count as usize];
        self.seek(off).ok()?;
        self.file.read_exact(&mut buf).ok()?;
        Some(buf)
    }
}

/// JPEG 头里的宽高。只读前 64 KB。
fn jpeg_dims(buf: &[u8]) -> Option<(u32, u32)> {
    if buf.len() < 4 || buf[0] != 0xFF || buf[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 <= buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = buf[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if len < 2 || i + 2 + len > buf.len() {
            return None;
        }
        if (0xC0..=0xC3).contains(&m) && len >= 7 {
            let h = u16::from_be_bytes([buf[i + 5], buf[i + 6]]) as u32;
            let w = u16::from_be_bytes([buf[i + 7], buf[i + 8]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += 2 + len;
    }
    None
}

#[derive(Clone, Copy)]
struct Candidate {
    offset: u64,
    count: u64,
    long_side: u64,
}

fn consider(tiff: &mut Tiff, offset: u64, count: u64, out: &mut Vec<Candidate>) {
    if count < 1024 || count > 128 * 1024 * 1024 {
        return;
    }
    if offset.checked_add(count).map_or(true, |end| end > tiff.len) {
        return;
    }
    let mut head = vec![0u8; 64 * 1024.min(count as usize)];
    if tiff.seek(offset).is_err() || tiff.file.read_exact(&mut head).is_err() {
        return;
    }
    let Some((w, h)) = jpeg_dims(&head) else {
        return;
    };
    out.push(Candidate {
        offset,
        count,
        long_side: w.max(h) as u64 * 100000 + w as u64,
    });
}

/// 解析 IFD 并收集 JPEG 候选。递归 SubIFD / ExifIFD。
fn walk(tiff: &mut Tiff, ifd: u64, depth: u32, out: &mut Vec<Candidate>) {
    if depth > 6 || ifd == 0 || ifd + 2 > tiff.len {
        return;
    }
    let mut count_b = [0u8; 2];
    if tiff.seek(ifd).is_err() || tiff.file.read_exact(&mut count_b).is_err() {
        return;
    }
    let n = tiff.u16(&count_b) as u64;
    if n == 0 || n > 4096 || ifd + 2 + n * 12 > tiff.len {
        return;
    }

    let mut compression = 1u32;
    let mut strip_offsets: Vec<u32> = Vec::new();
    let mut strip_counts: Vec<u32> = Vec::new();
    let mut jpeg_off = 0u32;
    let mut jpeg_len = 0u32;
    let mut jpg_raw: Option<(u32, u32)> = None;
    let mut sub_ifds: Vec<u32> = Vec::new();
    let mut exif_ifd = 0u32;

    for i in 0..n {
        let Some((tag, typ, cnt, value)) = tiff.entry(ifd + 2 + i * 12) else {
            continue;
        };
        match tag {
            TAG_COMPRESSION => {
                if let Some(v) = tiff.u32s(typ, cnt, value).and_then(|v| v.first().copied()) {
                    compression = v;
                }
            }
            TAG_STRIP_OFFSETS => {
                if let Some(v) = tiff.u32s(typ, cnt, value) {
                    strip_offsets = v;
                }
            }
            TAG_STRIP_COUNTS => {
                if let Some(v) = tiff.u32s(typ, cnt, value) {
                    strip_counts = v;
                }
            }
            TAG_JPEG_OFFSET => {
                if let Some(v) = tiff.u32s(typ, cnt, value).and_then(|v| v.first().copied()) {
                    jpeg_off = v;
                }
            }
            TAG_JPEG_LENGTH => {
                if let Some(v) = tiff.u32s(typ, cnt, value).and_then(|v| v.first().copied()) {
                    jpeg_len = v;
                }
            }
            TAG_JPG_FROM_RAW => {
                if typ == 7 && cnt > 1024 {
                    jpg_raw = Some((tiff.u32(&value), cnt));
                }
            }
            TAG_SUB_IFDS => {
                if let Some(v) = tiff.u32s(typ, cnt, value) {
                    sub_ifds = v;
                }
            }
            TAG_EXIF_IFD => {
                if let Some(v) = tiff.u32s(typ, cnt, value).and_then(|v| v.first().copied()) {
                    exif_ifd = v;
                }
            }
            _ => {}
        }
    }

    // JPEG 压缩（6 = old JPEG，7 = new JPEG）。CR2 的 IFD0 通常就是全尺寸预览。
    if matches!(compression, 6 | 7) && strip_offsets.len() == 1 && strip_counts.len() == 1 {
        consider(tiff, strip_offsets[0] as u64, strip_counts[0] as u64, out);
    }
    if jpeg_off > 0 && jpeg_len > 1024 {
        consider(tiff, jpeg_off as u64, jpeg_len as u64, out);
    }
    if let Some((off, len)) = jpg_raw {
        consider(tiff, off as u64, len as u64, out);
    }

    for sub in sub_ifds {
        walk(tiff, sub as u64, depth + 1, out);
    }
    if exif_ifd > 0 {
        walk(tiff, exif_ifd as u64, depth + 1, out);
    }
}

/// 从 CR2 里提取内嵌 JPEG 预览。优先分辨率最大的候选。
pub fn preview_jpeg(path: &Path) -> Option<Vec<u8>> {
    let mut tiff = Tiff::open(path)?;
    let ifd = tiff.first_ifd()?;
    let mut out = Vec::new();
    walk(&mut tiff, ifd, 0, &mut out);
    let best = out.into_iter().max_by_key(|c| c.long_side)?;
    let data = tiff.bytes(best.offset, best.count)?;
    // 只接受真正的 JPEG，并且末尾能看到 EOI（有些相机填充了尾部数据）
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    if !data.windows(2).rev().take(4096).any(|w| w == [0xFF, 0xD9]) {
        return None;
    }
    Some(data)
}

/// TIFF 里的 ICC profile（tag 34675）。非 TIFF 返回 None。
pub fn tiff_icc(path: &Path) -> Option<Vec<u8>> {
    let mut tiff = Tiff::open(path)?;
    let ifd = tiff.first_ifd()?;
    let mut count_b = [0u8; 2];
    tiff.seek(ifd).ok()?;
    tiff.file.read_exact(&mut count_b).ok()?;
    let n = tiff.u16(&count_b) as u64;
    if n == 0 || n > 4096 {
        return None;
    }
    for i in 0..n {
        let (tag, typ, cnt, value) = tiff.entry(ifd + 2 + i * 12)?;
        if tag == TAG_ICC_PROFILE && typ == 7 && cnt > 128 {
            let off = tiff.u32(&value) as u64;
            return tiff.bytes(off, cnt as u64);
        }
    }
    None
}
