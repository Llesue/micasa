//! 后台扫描文件夹列表。UI 先显示当前图，扫描完成后再补底片条和左右切换。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::files;
use crate::settings::Settings;

pub const WM_SCAN_READY: u32 = WM_APP + 3;

pub struct ScanResult {
    pub gen: u64,
    pub folder: Vec<PathBuf>,
    pub index: usize,
}

struct Pending {
    gen: u64,
    path: PathBuf,
    settings: Settings,
}

struct Shared {
    pending: Option<Pending>,
    quit: bool,
}

pub struct Scanner {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    latest: Arc<AtomicU64>,
    pub events: Receiver<ScanResult>,
}

impl Scanner {
    pub fn spawn(hwnd: HWND) -> Self {
        let (evt_tx, evt_rx) = channel::<ScanResult>();
        let latest = Arc::new(AtomicU64::new(0));
        let latest_for_worker = latest.clone();
        let hwnd_raw = hwnd.0 as isize;
        let shared = Arc::new((
            Mutex::new(Shared {
                pending: None,
                quit: false,
            }),
            Condvar::new(),
        ));
        let shared_for_worker = shared.clone();

        std::thread::Builder::new()
            .name("folder-scan".into())
            .spawn(move || {
                crate::threading::background_current(true, true);
                let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                loop {
                    let job = {
                        let (lock, cv) = &*shared_for_worker;
                        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if g.quit {
                                return;
                            }
                            if let Some(job) = g.pending.take() {
                                break job;
                            }
                            g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    if latest_for_worker.load(Ordering::SeqCst) != job.gen {
                        continue;
                    }
                    let t0 = std::time::Instant::now();
                    let (folder, index) = files::siblings(&job.path, &job.settings);
                    if latest_for_worker.load(Ordering::SeqCst) != job.gen {
                        continue;
                    }
                    crate::log::line(&format!(
                        "scan n={} in {:?}",
                        folder.len(),
                        t0.elapsed()
                    ));
                    let names: Vec<String> = folder
                        .iter()
                        .filter_map(|p| p.file_name())
                        .filter_map(|n| n.to_str())
                        .map(|n| n.to_string())
                        .collect();
                    crate::cache::store(&job.path, &names, job.settings.formats_mask());
                    let _ = evt_tx.send(ScanResult {
                        gen: job.gen,
                        folder,
                        index,
                    });
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_SCAN_READY, WPARAM(0), LPARAM(0));
                    }
                }
            })
            .expect("spawn scan thread");

        Self {
            shared,
            latest,
            events: evt_rx,
        }
    }

    pub fn request(&self, gen: u64, path: PathBuf, settings: Settings) {
        self.latest.store(gen, Ordering::SeqCst);
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        // 每类只保留最新请求，避免快速改格式设置时排队大量旧扫描。
        g.pending = Some(Pending {
            gen,
            path,
            settings,
        });
        cv.notify_one();
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.quit = true;
        cv.notify_one();
    }
}
