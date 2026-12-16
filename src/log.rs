//! 极简日志：写到 %TEMP%\micasa.log。
//!
//! 远程验证时没有控制台，日志是唯一能看到内部状态的办法。
//! 使用持久 BufWriter + 定时/关键事件 flush，避免每行 open/write/flush。

use std::io::{BufWriter, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

fn log_path() -> std::path::PathBuf {
    std::env::var_os("MICASA_LOG")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("micasa.log"))
}

fn explicit_log() -> bool {
    std::env::var_os("MICASA_LOG").is_some()
}

struct Logger {
    writer: Option<BufWriter<std::fs::File>>,
    last_flush: Instant,
}

fn logger() -> &'static Mutex<Logger> {
    static FILE: OnceLock<Mutex<Logger>> = OnceLock::new();
    FILE.get_or_init(|| {
        Mutex::new(Logger {
            writer: None,
            last_flush: Instant::now(),
        })
    })
}

pub fn init() {
    let path = log_path();
    // 追加而不是清空：单实例模式下第二个进程不能把第一个的日志冲掉
    let too_big = std::fs::metadata(&path)
        .map(|m| m.len() > 1_000_000)
        .unwrap_or(false);
    if too_big {
        let _ = std::fs::write(&path, b"");
    }
    if let Ok(mut slot) = logger().lock() {
        slot.writer = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()
            .map(|f| BufWriter::with_capacity(32 * 1024, f));
        slot.last_flush = Instant::now();
    }
    line(&format!("---- start pid={} ----", std::process::id()));
}

fn noisy_without_explicit_log(msg: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "timing ",
        "decode ",
        "frame ",
        "apply ",
        "crop ",
        "full session crop",
        "tile cache hit",
        "tile cache full decode",
        "capsule ",
        "mark ",
        "open smart",
        "refresh ",
        "zoomanim ",
        "zanim ",
        "anim appear",
        "glass refresh",
        "tile cache base",
        "cmyk ",
        "lcms ",
    ];
    PREFIXES.iter().any(|p| msg.starts_with(p))
}

pub fn line(msg: &str) {
    if !explicit_log() && noisy_without_explicit_log(msg) {
        return;
    }
    let mut slot = match logger().lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    if slot.writer.is_none() {
        let path = log_path();
        slot.writer = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
            .map(|f| BufWriter::with_capacity(32 * 1024, f));
        slot.last_flush = Instant::now();
    }
    let important = msg.starts_with("PANIC ")
        || msg.starts_with("FATAL")
        || msg.starts_with("---- start")
        || msg.starts_with("uploaded")
        || msg.starts_with("hard exit")
        || msg.starts_with("window shown")
        || msg.starts_with("settings ");
    let due = slot.last_flush.elapsed() >= Duration::from_millis(200);
    if let Some(f) = slot.writer.as_mut() {
        let _ = writeln!(f, "{msg}");
        if important || due {
            let _ = f.flush();
            slot.last_flush = Instant::now();
        }
    }
}

pub fn flush() {
    if let Ok(mut slot) = logger().lock() {
        if let Some(f) = slot.writer.as_mut() {
            let _ = f.flush();
        }
        slot.last_flush = Instant::now();
    }
}

/// 性能/内存基准日志开关（MICASA_BENCH=1）。
pub fn bench_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MICASA_BENCH").is_some())
}
