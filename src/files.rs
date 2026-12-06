//! 文件夹枚举、自然排序、EXIF 方向读取。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::settings::Settings;

/// 同一文件夹里的图片，按自然顺序排列，并返回当前文件的下标。
pub fn siblings(path: &Path, settings: &Settings) -> (Vec<PathBuf>, usize) {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };

    let mut list: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|p| p.is_file() && allows_path(settings, p))
            .collect(),
        Err(_) => Vec::new(),
    };

    if list.is_empty() {
        return (vec![path.to_path_buf()], 0);
    }

    list.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        natural_cmp(an, bn)
    });

    // 当前文件可能属于被关闭的格式：显式打开的文件仍然留在列表里
    let mut index = list.iter().position(|p| same_file(p, path));
    if index.is_none() {
        list.push(path.to_path_buf());
        list.sort_by(|a, b| {
            let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            natural_cmp(an, bn)
        });
        index = list.iter().position(|p| same_file(p, path));
    }

    (list, index.unwrap_or(0))
}

/// WebP 静态图和动画共用扩展名，读文件头区分后走不同的格式开关。
pub fn allows_path(settings: &Settings, path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("webp") {
        let key = if is_animated_webp(path) {
            "webp_anim"
        } else {
            "webp"
        };
        return settings.allows_group(key);
    }
    settings.allows_ext(ext)
}

fn is_animated_webp(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; 256];
    let n = f.read(&mut head).unwrap_or(0);
    let b = &head[..n];
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return false;
    }
    let mut i = 12usize;
    while i + 8 <= b.len() {
        let fourcc = &b[i..i + 4];
        let size = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        if fourcc == b"ANIM" {
            return true;
        }
        if fourcc == b"VP8X" && i + 9 <= b.len() && b[i + 8] & 0x02 != 0 {
            return true;
        }
        let next = i + 8 + size + (size & 1);
        if next <= i || next > b.len() {
            break;
        }
        i = next;
    }
    false
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    // 大小写不敏感的文件系统
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// 数字段按数值比较："img2" < "img10"
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let mut ai = a.char_indices().peekable();
    let mut bi = b.char_indices().peekable();

    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((_, ac)), Some((_, bc))) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    let an = take_number(&mut ai);
                    let bn = take_number(&mut bi);
                    let ord = an
                        .trim_start_matches('0')
                        .len()
                        .cmp(&bn.trim_start_matches('0').len())
                        .then_with(|| an.trim_start_matches('0').cmp(bn.trim_start_matches('0')));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    let al = ac.to_ascii_lowercase();
                    let bl = bc.to_ascii_lowercase();
                    if al != bl {
                        return al.cmp(&bl);
                    }
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

fn take_number(iter: &mut std::iter::Peekable<std::str::CharIndices<'_>>) -> String {
    let mut out = String::new();
    while let Some((_, c)) = iter.peek().copied() {
        if c.is_ascii_digit() {
            out.push(c);
            iter.next();
        } else {
            break;
        }
    }
    out
}

/// 读 EXIF Orientation。只支持 JPEG 与 TIFF，其余返回 1。
pub fn exif_orientation(path: &Path) -> u16 {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return 1,
    };

    let mut head = [0u8; 16];
    if file.read_exact(&mut head).is_err() {
        return 1;
    }

    // TIFF：II*\0 / MM\0*
    if is_tiff(&head) {
        return tiff_orientation_at(&mut file, 0).unwrap_or(1);
    }

    // JPEG：扫 APP1
    if head[0] != 0xFF || head[1] != 0xD8 {
        return 1;
    }

    let mut pos: u64 = 2;
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut steps = 0;

    while pos + 4 <= file_len && steps < 64 {
        steps += 1;
        if file.seek(SeekFrom::Start(pos)).is_err() {
            break;
        }
        let mut marker = [0u8; 2];
        if file.read_exact(&mut marker).is_err() {
            break;
        }
        if marker[0] != 0xFF {
            break;
        }

        // 无长度字段的标记
        let m = marker[1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            pos += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            break;
        }

        let mut len_bytes = [0u8; 2];
        if file.read_exact(&mut len_bytes).is_err() {
            break;
        }
        let len = u16::from_be_bytes(len_bytes) as u64;
        if len < 2 {
            break;
        }

        if m == 0xE1 && len >= 8 {
            let mut sig = [0u8; 6];
            if file.read_exact(&mut sig).is_ok() && &sig == b"Exif\0\0" {
                // TIFF 头紧跟在 Exif\0\0 之后
                let tiff_start = pos + 4 + 6;
                if let Some(o) = tiff_orientation_at(&mut file, tiff_start) {
                    return o;
                }
            }
        }

        pos += 2 + len;
    }

    1
}

fn is_tiff(head: &[u8; 16]) -> bool {
    (head[0] == b'I' && head[1] == b'I' && head[2] == 0x2A && head[3] == 0x00)
        || (head[0] == b'M' && head[1] == b'M' && head[2] == 0x00 && head[3] == 0x2A)
}

fn tiff_orientation_at(file: &mut File, base: u64) -> Option<u16> {
    file.seek(SeekFrom::Start(base)).ok()?;
    let mut hdr = [0u8; 8];
    file.read_exact(&mut hdr).ok()?;

    let little = match (&hdr[0], &hdr[1]) {
        (b'I', b'I') => true,
        (b'M', b'M') => false,
        _ => return None,
    };
    let rd16 = |b: &[u8]| {
        if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    };
    let rd32 = |b: &[u8]| {
        if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        }
    };

    let ifd_off = rd32(&hdr[4..8]) as u64;
    file.seek(SeekFrom::Start(base + ifd_off)).ok()?;

    let mut count_b = [0u8; 2];
    file.read_exact(&mut count_b).ok()?;
    let count = rd16(&count_b);

    for _ in 0..count.min(512) {
        let mut entry = [0u8; 12];
        if file.read_exact(&mut entry).is_err() {
            return None;
        }
        let tag = rd16(&entry[0..2]);
        if tag == 0x0112 {
            let value = rd16(&entry[8..10]);
            if (1..=8).contains(&value) {
                return Some(value);
            }
            return None;
        }
    }

    None
}
