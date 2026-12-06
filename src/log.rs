//! 极简日志：写到 %TEMP%\micasa.log。
//!
//! 远程验证时没有控制台，日志是唯一能看到内部状态的办法。

use std::io::Write;

pub fn init() {
    let path = std::env::temp_dir().join("micasa.log");
    let _ = std::fs::write(&path, b"");
    line(&format!("start pid={}", std::process::id()));
}

pub fn line(msg: &str) {
    let path = std::env::temp_dir().join("micasa.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{msg}");
        let _ = f.flush();
    }
}
