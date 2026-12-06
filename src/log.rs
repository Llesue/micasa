//! 极简日志：写到 %TEMP%\micasa.log。
//!
//! 远程验证时没有控制台，日志是唯一能看到内部状态的办法。

use std::io::Write;

fn log_path() -> std::path::PathBuf {
    std::env::var_os("MICASA_LOG")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("micasa.log"))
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
    line(&format!("---- start pid={} ----", std::process::id()));
}

pub fn line(msg: &str) {
    let path = log_path();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{msg}");
        let _ = f.flush();
    }
}
