//! 文件夹列表缓存。
//!
//! 只缓存“目录里有哪些文件名 + 排序”，不缓存缩略图、EXIF、评分。
//! 命中条件：同一路径、同一卷序列号、目录 mtime 未变；TTL 过期仍先用旧列表，
//! 同时让后台重扫。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};

const MAGIC: &[u8; 4] = b"MCF1";
const VERSION: u32 = 1;
const TTL_SECS: u64 = 7 * 24 * 60 * 60;
const MAX_FILES: usize = 128;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CACHE_FILE: u64 = 32 * 1024 * 1024;

pub struct Cached {
    pub names: Vec<String>,
    /// mtime/TTL 已过期，列表仍可用于先导航，但应后台重扫。
    pub stale: bool,
}

/// 缓存目录。便携版放 exe 旁边；不可写时返回 None（只内存缓存）。
pub fn cache_directory() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("MICASA_CACHE_DIR") {
        let p = PathBuf::from(custom);
        if fs::create_dir_all(&p).is_ok() {
            return Some(p);
        }
        return None;
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let dir = if exe_dir.join("micasa.ini").exists() {
        exe_dir.join("micasa-cache")
    } else {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("micasa").join("folder-cache")
    };
    if fs::create_dir_all(&dir).is_err() {
        return None;
    }
    Some(dir)
}

/// 读取缓存。路径不同/卷不同/损坏都返回 None；mtime 或 TTL 过期标记 stale。
pub fn load(path: &Path, formats: u32) -> Option<Cached> {
    let dir = cache_directory()?;
    let current = Snapshot::capture(path)?;
    let file = dir.join(format!("{:016x}.mcf", hash_key(path)));
    let meta = fs::metadata(&file).ok()?;
    if meta.len() > MAX_CACHE_FILE {
        return None;
    }
    let data = fs::read(&file).ok()?;
    let parsed = parse(&data)?;
    if parsed.volume != current.volume || parsed.formats != formats {
        return None;
    }
    let now = unix_now();
    let stale =
        parsed.dir_mtime != current.mtime || parsed.cached_at.saturating_add(TTL_SECS) < now;
    Some(Cached {
        names: parsed.names,
        stale,
    })
}

/// 扫描完成后写入缓存，并在后台（调用线程）做一次 LRU 清理。
pub fn store(path: &Path, names: &[String], formats: u32) {
    let Some(dir) = cache_directory() else { return };
    let Some(current) = Snapshot::capture(path) else {
        return;
    };
    if names.is_empty() {
        return;
    }
    let file = dir.join(format!("{:016x}.mcf", hash_key(path)));
    let mut data = Vec::with_capacity(64 + names.iter().map(|n| n.len() + 4).sum::<usize>());
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&VERSION.to_le_bytes());
    data.extend_from_slice(&current.volume.to_le_bytes());
    data.extend_from_slice(&current.mtime.to_le_bytes());
    data.extend_from_slice(&unix_now().to_le_bytes());
    data.extend_from_slice(&formats.to_le_bytes());
    data.extend_from_slice(&(names.len() as u32).to_le_bytes());
    for name in names {
        let bytes = name.as_bytes();
        if bytes.len() > u32::MAX as usize {
            return;
        }
        data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        data.extend_from_slice(bytes);
    }

    let tmp = dir.join(format!(
        "{:016x}.tmp",
        std::process::id() as u64 ^ hash_key(path)
    ));
    let ok = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&data)?;
        f.sync_all().ok();
        fs::rename(&tmp, &file)
    })();
    if ok.is_err() {
        let _ = fs::remove_file(&tmp);
        return;
    }
    cleanup(&dir);
}

struct Snapshot {
    volume: u32,
    mtime: u64,
}

impl Snapshot {
    fn capture(path: &Path) -> Option<Self> {
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let meta = fs::metadata(dir).ok()?;
        if !meta.is_dir() {
            return None;
        }
        use std::os::windows::fs::MetadataExt;
        Some(Self {
            volume: volume_serial(dir).unwrap_or(0),
            mtime: meta.last_write_time(),
        })
    }
}

struct Parsed {
    volume: u32,
    dir_mtime: u64,
    cached_at: u64,
    formats: u32,
    names: Vec<String>,
}

fn parse(data: &[u8]) -> Option<Parsed> {
    if data.len() < 36 || &data[0..4] != MAGIC {
        return None;
    }
    let mut p = 4usize;
    let version = read_u32(data, &mut p)?;
    if version != VERSION {
        return None;
    }
    let volume = read_u32(data, &mut p)?;
    let dir_mtime = read_u64(data, &mut p)?;
    let cached_at = read_u64(data, &mut p)?;
    let formats = read_u32(data, &mut p)?;
    let count = read_u32(data, &mut p)? as usize;
    if count == 0 || count > 2_000_000 {
        return None;
    }
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u32(data, &mut p)? as usize;
        if len > 32_768 || p + len > data.len() {
            return None;
        }
        let name = std::str::from_utf8(&data[p..p + len]).ok()?;
        if name.is_empty() || name.contains(['/', '\\', '\0']) {
            return None;
        }
        names.push(name.to_string());
        p += len;
    }
    if p != data.len() {
        return None;
    }
    Some(Parsed {
        volume,
        dir_mtime,
        cached_at,
        formats,
        names,
    })
}

fn read_u32(data: &[u8], p: &mut usize) -> Option<u32> {
    let b = data.get(*p..*p + 4)?;
    *p += 4;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_u64(data: &[u8], p: &mut usize) -> Option<u64> {
    let b = data.get(*p..*p + 8)?;
    *p += 8;
    Some(u64::from_le_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}

/// 文件夹走 hash，路径不写进文件名。
fn hash_key(path: &Path) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in path.to_string_lossy().to_lowercase().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn volume_serial(dir: &Path) -> Option<u32> {
    let wide: Vec<u16> = dir
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut root = [0u16; 260];
        GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root).ok()?;
        let mut serial = 0u32;
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            None,
            Some(&mut serial),
            None,
            None,
            None,
        )
        .ok()?;
        Some(serial)
    }
}

fn cleanup(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("mcf") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        files.push((p, meta.modified().unwrap_or(UNIX_EPOCH), meta.len()));
    }
    let total: u64 = files.iter().map(|(_, _, n)| *n).sum();
    if files.len() <= MAX_FILES && total <= MAX_BYTES {
        return;
    }
    files.sort_by_key(|(_, t, _)| *t);
    let mut count = files.len();
    let mut bytes = total;
    for (p, _, n) in files {
        if count <= MAX_FILES && bytes <= MAX_BYTES {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            count -= 1;
            bytes = bytes.saturating_sub(n);
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
