//! 后台扫描文件夹列表。UI 先显示当前图，扫描完成后再补底片条和左右切换。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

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

enum Job {
    Scan {
        gen: u64,
        path: PathBuf,
        settings: Settings,
    },
    Quit,
}

pub struct Scanner {
    tx: Sender<Job>,
    latest: Arc<AtomicU64>,
    pub events: Receiver<ScanResult>,
}

impl Scanner {
    pub fn spawn(hwnd: HWND) -> Self {
        let (job_tx, job_rx) = channel::<Job>();
        let (evt_tx, evt_rx) = channel::<ScanResult>();
        let latest = Arc::new(AtomicU64::new(0));
        let latest_for_worker = latest.clone();
        let hwnd_raw = hwnd.0 as isize;

        std::thread::Builder::new()
            .name("folder-scan".into())
            .spawn(move || {
                let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                while let Ok(job) = job_rx.recv() {
                    match job {
                        Job::Quit => break,
                        Job::Scan {
                            gen,
                            path,
                            settings,
                        } => {
                            if latest_for_worker.load(Ordering::SeqCst) != gen {
                                continue;
                            }
                            let t0 = std::time::Instant::now();
                            let (folder, index) = files::siblings(&path, &settings);
                            if latest_for_worker.load(Ordering::SeqCst) != gen {
                                continue;
                            }
                            crate::log::line(&format!(
                                "scan n={} in {:?}",
                                folder.len(),
                                t0.elapsed()
                            ));
                            // 缓存只存 UTF-8 文件名；非 UTF-8 名字留给内存列表。
                            let names: Vec<String> = folder
                                .iter()
                                .filter_map(|p| p.file_name())
                                .filter_map(|n| n.to_str())
                                .map(|n| n.to_string())
                                .collect();
                            crate::cache::store(&path, &names, settings.formats_mask());
                            let _ = evt_tx.send(ScanResult { gen, folder, index });
                            unsafe {
                                let _ =
                                    PostMessageW(Some(hwnd), WM_SCAN_READY, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                }
            })
            .expect("spawn scan thread");

        Self {
            tx: job_tx,
            latest,
            events: evt_rx,
        }
    }

    pub fn request(&self, gen: u64, path: PathBuf, settings: Settings) {
        self.latest.store(gen, Ordering::SeqCst);
        let _ = self.tx.send(Job::Scan {
            gen,
            path,
            settings,
        });
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Quit);
    }
}
