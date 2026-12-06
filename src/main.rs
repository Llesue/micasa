#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apng;
mod app;
mod backdrop;
mod decode;
mod details;
mod files;
mod gif;
mod i18n;
mod log;
mod render;
mod rotate;
mod settings;
mod settings_ui;
mod svg;
mod thumbs;
mod view;
mod window;

use std::path::PathBuf;

fn main() {
    // 每个显示器独立 DPI，避免系统位图拉伸导致的模糊
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }

    log::init();
    std::panic::set_hook(Box::new(|info| {
        crate::log::line(&format!("PANIC {info}"));
    }));
    let path = match std::env::args_os().nth(1).map(PathBuf::from) {
        Some(path) => path,
        None => {
            // 没有参数时弹系统文件选择器；用设置里的语言显示对话框。
            let _ = settings::Settings::load();
            match window::pick_image() {
                Some(path) => path,
                None => return,
            }
        }
    };
    let lock = window::acquire_instance_lock();
    if matches!(lock, window::LockState::Secondary) {
        // 主实例可能还在初始化，等它的窗口
        log::line("instance: secondary");
        let mut existing = None;
        for _ in 0..60 {
            existing = window::find_existing();
            if existing.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        match existing {
            Some(h) => window::send_open(h, &path),
            None => log::line("instance: primary window not found"),
        }
        return;
    }
    // Primary 已拿到锁；Unavailable 时退回窗口查找
    let mut existing = window::find_existing();
    for _ in 0..3 {
        if existing.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
        existing = window::find_existing();
    }
    log::line(&format!("existing={}", existing.is_some()));
    if let Some(existing) = existing {
        window::send_open(existing, &path);
        return;
    }

    if let Err(err) = app::run(path) {
        log::line(&format!("FATAL: {err}"));
        if std::env::var_os("MICASA_QUIET").is_none() {
            let text = format!("micasa 启动失败\n\n{err}");
            window::message_box(&text);
        }
        std::process::exit(1);
    }
}
