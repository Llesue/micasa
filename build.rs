//! 把 Windows 图标资源编译进 exe。Linux 交叉编译用 llvm-rc，Windows 用 rc.exe。

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/micasa.ico");
    println!("cargo:rerun-if-changed=assets/micasa.rc");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let res = format!("{out}/micasa.res");
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");

    let tools: Vec<String> = match std::env::var("RC") {
        Ok(rc) => vec![rc],
        Err(_) if cfg!(windows) => vec!["rc".into(), "llvm-rc".into()],
        Err(_) => vec!["llvm-rc".into()],
    };
    for rc in tools {
        match Command::new(&rc)
            .current_dir(&manifest)
            .args(["/fo", &res, "assets/micasa.rc"])
            .status()
        {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg={res}");
                return;
            }
            Ok(s) => println!("cargo:warning=icon resource failed ({rc}, status {s})"),
            Err(e) => println!("cargo:warning=icon resource skipped ({rc}: {e})"),
        }
    }
}
