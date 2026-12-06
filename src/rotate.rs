//! 旋转：改写 JPEG/TIFF 里的 EXIF Orientation，不重编码像素。
//!
//! 与资源管理器"向右旋转"等价，但不依赖外壳属性处理器——
//! 直接定位到 IFD0 里的 0x0112 条目，改写那 2 个字节。

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// 顺时针 / 逆时针旋转 90°。成功返回，失败返回给用户看的消息。
pub fn rotate(path: &Path, clockwise: bool) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| "文件只读或无法写入，旋转未保存".to_string())?;

    let mut head = [0u8; 16];
    file.read_exact(&mut head).map_err(|_| "无法读取文件".to_string())?;

    let slot = if head[0] == 0xFF && head[1] == 0xD8 {
        find_jpeg(&mut file).ok_or_else(|| "这张图没有 EXIF 方向信息".to_string())?
    } else if is_tiff(&head) {
        find_tiff(&mut file, 0).ok_or_else(|| "这张图没有 EXIF 方向信息".to_string())?
    } else {
        return Err("当前格式不支持旋转".to_string());
    };

    let next = advance(slot.current, clockwise);
    let bytes = if slot.little {
        next.to_le_bytes()
    } else {
        next.to_be_bytes()
    };

    file.seek(SeekFrom::Start(slot.value_offset))
        .map_err(|_| "写入失败".to_string())?;
    file.write_all(&bytes).map_err(|_| "写入失败".to_string())?;
    file.flush().map_err(|_| "写入失败".to_string())?;
    Ok(())
}

struct Slot {
    value_offset: u64,
    little: bool,
    current: u16,
}

fn advance(current: u16, clockwise: bool) -> u16 {
    // D4 群里的两个循环：非镜像与镜像
    match (clockwise, current) {
        (true, 1) => 6,
        (true, 6) => 3,
        (true, 3) => 8,
        (true, 8) => 1,
        (true, 2) => 7,
        (true, 7) => 4,
        (true, 4) => 5,
        (true, 5) => 2,
        (false, 1) => 8,
        (false, 8) => 3,
        (false, 3) => 6,
        (false, 6) => 1,
        (false, 2) => 5,
        (false, 5) => 4,
        (false, 4) => 7,
        (false, 7) => 2,
        _ => 1,
    }
}

fn is_tiff(head: &[u8; 16]) -> bool {
    (head[0] == b'I' && head[1] == b'I' && head[2] == 0x2A && head[3] == 0x00)
        || (head[0] == b'M' && head[1] == b'M' && head[2] == 0x00 && head[3] == 0x2A)
}

fn find_jpeg(file: &mut std::fs::File) -> Option<Slot> {
    let len = file.metadata().ok()?.len();
    let mut pos: u64 = 2;
    let mut steps = 0;

    while pos + 4 <= len && steps < 64 {
        steps += 1;
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut m = [0u8; 2];
        file.read_exact(&mut m).ok()?;
        if m[0] != 0xFF {
            return None;
        }
        let marker = m[1];
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            pos += 2;
            continue;
        }
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }

        let mut len_b = [0u8; 2];
        file.read_exact(&mut len_b).ok()?;
        let seg_len = u16::from_be_bytes(len_b) as u64;
        if seg_len < 2 {
            return None;
        }

        if marker == 0xE1 && seg_len >= 8 {
            let mut sig = [0u8; 6];
            file.read_exact(&mut sig).ok()?;
            if &sig == b"Exif\0\0" {
                let tiff_start = pos + 4 + 6;
                if let Some(s) = find_tiff(file, tiff_start) {
                    return Some(s);
                }
            }
        }

        pos += 2 + seg_len;
    }

    None
}

fn find_tiff(file: &mut std::fs::File, base: u64) -> Option<Slot> {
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

    for i in 0..count.min(512) {
        let entry_pos = base + ifd_off + 2 + (i as u64) * 12;
        let mut entry = [0u8; 12];
        file.read_exact(&mut entry).ok()?;
        let tag = rd16(&entry[0..2]);
        if tag == 0x0112 {
            let current = rd16(&entry[8..10]);
            if !(1..=8).contains(&current) {
                return None;
            }
            return Some(Slot {
                value_offset: entry_pos + 8,
                little,
                current,
            });
        }
    }

    None
}
