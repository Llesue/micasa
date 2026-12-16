#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apng;
mod app;
mod backdrop;
mod bufpool;
mod cache;
mod decode;
mod details;
mod files;
mod gif;
mod i18n;
mod log;
mod prefetch;
mod print;
mod probe;
mod raw;
mod render;
mod rotate;
mod scan;
mod settings;
mod settings_ui;
mod shellthumb;
mod simd;
mod svg;
mod thumbs;
mod tilecache;
mod tile_ring;
mod threading;
mod view;
mod wuc;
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
    let arg = std::env::args_os().nth(1).map(PathBuf::from);

    // 先拿单实例锁，再决定是否弹文件对话框：否则无参数进程会在拿锁之前
    // 就停在对话框里，看起来像“窗口关了进程还在”。
    let lock = window::acquire_instance_lock();
    if matches!(&lock, window::LockState::Secondary) {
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
        match (existing, arg) {
            (Some(h), Some(path)) => window::send_open(h, &path),
            (Some(h), None) => window::focus(h),
            (None, _) => log::line("instance: primary window not found"),
        }
        return;
    }
    // Primary 已拿到锁；Unavailable 时退回窗口查找
    tilecache::cleanup_thread();
    let path = match arg {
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
        hard_exit(1);
    }
    // 窗口已经销毁。进程不在这里等 thread-local App 析构：
    // 大图的 D2D/DComp 清理可能卡住，worker 线程也可能还在跑。
    hard_exit(0);
}

/// 硬终止进程：ExitProcess 会跑 DLL_PROCESS_DETACH，D3D/DComp/WIC 或
/// 大图纹理在 detach 阶段可能卡几分钟；TerminateProcess 直接让内核回收。
pub(crate) fn hard_exit(code: u32) -> ! {
    crate::log::line(&format!("hard exit {code}"));
    crate::log::flush();
    unsafe {
        let _ = windows::Win32::System::Threading::TerminateProcess(
            windows::Win32::System::Threading::GetCurrentProcess(),
            code,
        );
    }
    std::process::abort()
}
