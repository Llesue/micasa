//! 大块 BGRA 像素缓冲池：按容量复用，避免频繁分配/清零几十 MB 内存。
//! 仅用于会被完整覆写的临时解码缓冲；池上限 64MB，低内存时可整体释放。

use std::sync::{Mutex, OnceLock};

struct Pool {
    bufs: Vec<Vec<u8>>,
    bytes: usize,
}

const MAX_BYTES: usize = 64 * 1024 * 1024;

fn pool() -> &'static Mutex<Pool> {
    static POOL: OnceLock<Mutex<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        Mutex::new(Pool {
            bufs: Vec::new(),
            bytes: 0,
        })
    })
}

/// 取一块长度至少 `len` 的缓冲（长度恰为 `len`）。
/// 复用块可能包含旧像素，调用方必须完整覆写后再读取。
pub fn acquire(len: usize) -> Vec<u8> {
    if len == 0 {
        return Vec::new();
    }
    if let Ok(mut p) = pool().lock() {
        // 优先选刚好够用的最小块，减少大块被小块占用。
        let mut best: Option<(usize, usize)> = None;
        for (i, b) in p.bufs.iter().enumerate() {
            if b.capacity() >= len {
                let score = b.capacity();
                if best.map(|(_, s)| score < s).unwrap_or(true) {
                    best = Some((i, score));
                }
            }
        }
        if let Some((i, _)) = best {
            let mut b = p.bufs.swap_remove(i);
            p.bytes = p.bytes.saturating_sub(b.capacity());
            if b.len() >= len {
                b.truncate(len);
            } else {
                b.resize(len, 0);
            }
            return b;
        }
    }
    vec![0u8; len]
}

/// 归还缓冲；超限时按归还顺序丢弃。
pub fn release(buf: Vec<u8>) {
    let cap = buf.capacity();
    if cap == 0 || cap > MAX_BYTES / 2 {
        return;
    }
    // 保留当前长度/内容：同尺寸复用时 acquire 只需 truncate，不会清零。
    if let Ok(mut p) = pool().lock() {
        if p.bytes + cap > MAX_BYTES {
            // 先从旧的开始丢
            while p.bytes + cap > MAX_BYTES && !p.bufs.is_empty() {
                if let Some(old) = p.bufs.first() {
                    p.bytes = p.bytes.saturating_sub(old.capacity());
                }
                p.bufs.remove(0);
            }
            if p.bytes + cap > MAX_BYTES {
                return;
            }
        }
        p.bytes += cap;
        p.bufs.push(buf);
    }
}

/// 低内存/最小化时释放池内缓冲。
pub fn trim() {
    if let Ok(mut p) = pool().lock() {
        p.bufs.clear();
        p.bytes = 0;
    }
    crate::tilecache::trim_memory();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reuse_same_size() {
        let mut a = acquire(1024);
        a.fill(7);
        release(a);
        let b = acquire(1024);
        assert_eq!(b.len(), 1024);
    }
}
