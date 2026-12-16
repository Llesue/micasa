//! 文件探测结果的小型 LRU 缓存（key = path + size + mtime）。
//! 避免快速连翻/旋转/缓存查找时反复打开读取同一文件头。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub fn stamp(path: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some((m.len(), mtime))
}

struct Entry<T> {
    key: (PathBuf, u64, u64),
    value: T,
}

pub struct Cache<T> {
    cap: usize,
    entries: Mutex<VecDeque<Entry<T>>>,
}

impl<T: Clone> Cache<T> {
    pub const fn new(cap: usize) -> Self {
        Self {
            cap,
            entries: Mutex::new(VecDeque::new()),
        }
    }

    pub fn get(&self, key: &(PathBuf, u64, u64)) -> Option<T> {
        let mut q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let pos = q.iter().position(|e| &e.key == key)?;
        let e = q.remove(pos)?;
        let v = e.value.clone();
        q.push_back(e);
        Some(v)
    }

    pub fn put(&self, key: (PathBuf, u64, u64), value: T) {
        let mut q = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = q.iter().position(|e| e.key == key) {
            q.remove(pos);
        }
        q.push_back(Entry { key, value });
        while q.len() > self.cap {
            q.pop_front();
        }
    }

}

pub fn cached<T: Clone, F: FnOnce() -> T>(cache: &'static OnceLock<Cache<T>>, path: &Path, f: F) -> T {
    let cache = cache.get_or_init(|| Cache::new(128));
    let Some((len, mtime)) = stamp(path) else {
        return f();
    };
    let key = (path.to_path_buf(), len, mtime);
    if let Some(v) = cache.get(&key) {
        return v;
    }
    let v = f();
    cache.put(key, v.clone());
    v
}
