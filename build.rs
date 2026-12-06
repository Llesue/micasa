//! 把 Windows 图标和版本资源编译进 exe。Linux 交叉编译用 llvm-rc，Windows 用 rc.exe。

use std::fs;
use std::process::Command;

fn compile(rc: &str, manifest: &str, src: &str, out: &str) -> bool {
    match Command::new(rc)
        .current_dir(manifest)
        .args(["/fo", out, src])
        .status()
    {
        Ok(s) if s.success() => true,
        Ok(s) => {
            println!("cargo:warning=resource failed ({rc} {src}, status {s})");
            false
        }
        Err(e) => {
            println!("cargo:warning=resource skipped ({rc} {src}: {e})");
            false
        }
    }
}

fn version_rc() -> String {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut parts = version
        .split('.')
        .map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
        })
        .map(|p| p.parse::<u16>().unwrap_or(0))
        .collect::<Vec<_>>();
    while parts.len() < 4 {
        parts.push(0);
    }
    let v = format!("{},{},{},{}", parts[0], parts[1], parts[2], parts[3]);
    format!(
        r#"1 VERSIONINFO
FILEVERSION {v}
PRODUCTVERSION {v}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Micasa"
            VALUE "FileDescription", "Micasa image viewer"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "micasa"
            VALUE "LegalCopyright", "Copyright (c) 2026 Micasa contributors. MIT License."
            VALUE "OriginalFilename", "micasa.exe"
            VALUE "ProductName", "Micasa"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    )
}

fn main() {
    println!("cargo:rerun-if-changed=assets/micasa.ico");
    println!("cargo:rerun-if-changed=assets/micasa.rc");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let icon_res = format!("{out}/micasa.res");
    let ver_src = format!("{out}/micasa-version.rc");
    let ver_res = format!("{out}/micasa-version.res");
    fs::write(&ver_src, version_rc()).expect("write version resource");

    let tools: Vec<String> = match std::env::var("RC") {
        Ok(rc) => vec![rc],
        Err(_) if cfg!(windows) => vec!["rc".into(), "llvm-rc".into()],
        Err(_) => vec!["llvm-rc".into()],
    };
    for rc in tools {
        if !compile(&rc, &manifest, "assets/micasa.rc", &icon_res) {
            continue;
        }
        println!("cargo:rustc-link-arg={icon_res}");
        if compile(&rc, &manifest, &ver_src, &ver_res) {
            println!("cargo:rustc-link-arg={ver_res}");
        }
        return;
    }
    println!("cargo:warning=icon resource skipped (no working rc compiler)");
}
