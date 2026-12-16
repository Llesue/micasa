//! WIC 解码线程。
//!
//! 约束：WIC 对象不跨线程。解码线程独占 factory 与解码器，
//! 只把 RGBA 像素回传给 UI 线程。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, RwLock};

use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppCMYK, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapCodecInfo, IWICBitmapDecoder, IWICBitmapSource, IWICImagingFactory, IWICStream,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
    WICComponentEnumerateDefault, WICDecodeMetadataCacheOnDemand, WICDecoder, WICRect,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::files;
use crate::i18n::t;

pub const WM_FRAME_READY: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExtensionSupport {
    pub webp: bool,
    pub heic: bool,
    pub avif: bool,
}

/// 探测系统已安装的 WIC 扩展解码器（只在设置窗口打开/获得焦点时调用，并缓存结果）。
pub fn extension_support() -> ExtensionSupport {
    let mut support = ExtensionSupport::default();
    let factory: IWICImagingFactory = match unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(f) => f,
        Err(_) => return support,
    };
    unsafe {
        let Ok(enumerator) = factory.CreateComponentEnumerator(
            WICDecoder.0 as u32,
            WICComponentEnumerateDefault.0 as u32,
        ) else {
            return support;
        };
        let mut item = [None];
        loop {
            if enumerator.Next(&mut item, None).is_err() {
                break;
            }
            let Some(unk) = item[0].take() else {
                break;
            };
            let Ok(info) = unk.cast::<IWICBitmapCodecInfo>() else {
                continue;
            };
            let mut buf = [0u16; 256];
            let mut actual = 0u32;
            if info.GetFileExtensions(&mut buf, &mut actual).is_err() {
                continue;
            }
            let end = (actual as usize).min(buf.len());
            let text = String::from_utf16_lossy(&buf[..end]).to_ascii_lowercase();
            for part in text.split([';', ',', ' ', '\0']) {
                let ext = part.trim().trim_start_matches('*').trim_start_matches('.');
                match ext {
                    "webp" => support.webp = true,
                    "heic" | "heif" => support.heic = true,
                    "avif" => support.avif = true,
                    _ => {}
                }
            }
        }
    }
    if support.heic && !hevc_decoder_available() {
        support.heic = false;
    }
    support
}

fn hevc_decoder_available() -> bool {
    use windows::Win32::Media::MediaFoundation::{
        MFTEnumEx, IMFActivate, MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_ALL,
        MFT_REGISTER_TYPE_INFO, MFMediaType_Video, MFVideoFormat_HEVC, MFVideoFormat_NV12,
    };
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_HEVC,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    let ok = unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            MFT_ENUM_FLAG_ALL,
            Some(&input),
            Some(&output),
            &mut activates,
            &mut count,
        )
    }
    .is_ok();
    if !ok || activates.is_null() {
        return false;
    }
    unsafe {
        for i in 0..count as usize {
            let slot = &mut *activates.add(i);
            if let Some(activate) = slot.take() {
                drop(activate);
            }
        }
        CoTaskMemFree(Some(activates as *const core::ffi::c_void));
    }
    count > 0
}

/// 大图缓存按文件类型分组：progressive JPEG / TIFF / PNG / other。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheClass {
    Progressive,
    Tiff,
    Png,
    Other,
}

impl CacheClass {
    pub fn index(self) -> usize {
        match self {
            Self::Progressive => 0,
            Self::Tiff => 1,
            Self::Png => 2,
            Self::Other => 3,
        }
    }
}

#[derive(Clone, Copy)]
pub struct CachePolicy {
    pub enabled: bool,
    pub trigger_ms: u32,
    pub min_pixels: u64,
    pub max_pixels: u64,
    /// 按 CacheClass::index() 排列的每百万像素耗时估计
    pub ms_per_mp: [f32; 4],
}

impl CachePolicy {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            trigger_ms: 0,
            min_pixels: u64::MAX,
            max_pixels: 0,
            ms_per_mp: [0.0; 4],
        }
    }

    pub fn should_cache(&self, class: CacheClass, pixels: u64) -> bool {
        if !self.enabled || pixels < self.min_pixels || pixels > self.max_pixels {
            return false;
        }
        let estimate = pixels as f32 / 1_000_000.0 * self.ms_per_mp[class.index()];
        self.trigger_ms == 0 || estimate >= self.trigger_ms as f32
    }
}

fn available_physical() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut m = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            m.ullAvailPhys
        } else {
            u64::MAX
        }
    }
}

fn cpu_busy_percent() -> Option<f32> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;
    fn val(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
    }
    unsafe {
        let mut idle1 = FILETIME::default();
        let mut kernel1 = FILETIME::default();
        let mut user1 = FILETIME::default();
        GetSystemTimes(Some(&mut idle1), Some(&mut kernel1), Some(&mut user1)).ok()?;
        std::thread::sleep(std::time::Duration::from_millis(60));
        let mut idle2 = FILETIME::default();
        let mut kernel2 = FILETIME::default();
        let mut user2 = FILETIME::default();
        GetSystemTimes(Some(&mut idle2), Some(&mut kernel2), Some(&mut user2)).ok()?;
        let idle = val(idle2).saturating_sub(val(idle1));
        let kernel = val(kernel2).saturating_sub(val(kernel1));
        let user = val(user2).saturating_sub(val(user1));
        let total = kernel + user;
        if total == 0 {
            None
        } else {
            Some((1.0 - idle as f32 / total as f32).clamp(0.0, 1.0) * 100.0)
        }
    }
}

/// CPU 采样要 sleep 60ms；1 秒内重复调用直接复用上一次结果，
/// 避免缩放/切页时连续试探把解码线程拖慢。
fn load_sample() -> (f32, u64) {
    static SAMPLE: std::sync::Mutex<Option<(std::time::Instant, f32, u64)>> =
        std::sync::Mutex::new(None);
    let mut guard = SAMPLE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, busy, free)) = *guard {
        if t.elapsed() < std::time::Duration::from_secs(1) {
            return (busy, free);
        }
    }
    let busy = cpu_busy_percent().unwrap_or(0.0);
    let free = available_physical();
    *guard = Some((std::time::Instant::now(), busy, free));
    (busy, free)
}

/// 采样/建缓存前看负载：CPU 过高或可用内存不足就先不建，避免和重任务互相拖慢。
fn cache_load_ok(min_free_bytes: u64) -> bool {
    let (busy, free) = load_sample();
    busy <= 65.0 && free >= min_free_bytes
}

pub fn cache_class(path: &std::path::Path) -> CacheClass {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if (matches!(ext.as_str(), "jpg" | "jpeg" | "jpe" | "jfif")) && jpeg_is_progressive(path) {
        CacheClass::Progressive
    } else if matches!(ext.as_str(), "tif" | "tiff") {
        CacheClass::Tiff
    } else if ext == "png" {
        CacheClass::Png
    } else {
        CacheClass::Other
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub struct Frame {
    pub gen: u64,
    pub refine: bool,
    /// 是否为缩略图占位帧
    pub preview: bool,
    /// 位图实际尺寸
    pub width: u32,
    pub height: u32,
    /// 原图显示尺寸（已应用方向），用于布局
    pub disp_w: u32,
    pub disp_h: u32,
    /// 原图最长边，用于判断是否已经解到极限，避免小图反复精修
    pub full_side: u32,
    /// 是否真的含有半透明像素（决定要不要画棋盘格底）
    pub has_alpha: bool,
    /// GIF 动画帧（第一帧同时放在 pixels 里）
    pub anim: Option<crate::gif::Anim>,
    /// 流式动画元数据（首帧在 pixels 里，其余帧通过 AnimFrame 事件到达）
    pub anim_meta: Option<crate::gif::AnimMeta>,
    /// 多页 TIFF 的当前页（0 基）和总页数
    pub page: u32,
    pub pages: u32,
    /// 当前文件是否支持旋转（探测在解码线程完成）
    pub rotate: crate::rotate::Support,
    /// 静态大图的视口裁剪；None 表示整图
    pub crop: Option<CropRect>,
    pub pixels: Arc<Vec<u8>>,
}

pub enum Event {
    Frame(Frame),
    AnimFrame {
        gen: u64,
        cycle: u32,
        index: u32,
        width: u32,
        height: u32,
        delay: u32,
        has_alpha: bool,
        pixels: Vec<u8>,
    },
    Error { gen: u64, message: String },
    CropFailed { gen: u64, message: String },
    CacheSample { class: CacheClass, elapsed_ms: u32, pixels: u64 },
}

pub enum Job {
    Open {
        path: PathBuf,
        gen: u64,
        max_side: u32,
        page: u32,
    },
    Refine {
        path: PathBuf,
        gen: u64,
        max_side: u32,
        page: u32,
    },
    Crop {
        path: PathBuf,
        gen: u64,
        crop: CropRect,
        max_side: u32,
        page: u32,
    },
    CacheDone { gen: u64 },
    Trim,
    Quit,
}

struct AnimFlow {
    gen: AtomicU64,
    cycle: std::sync::atomic::AtomicU32,
    ack: AtomicU64,
}

pub struct Decoder {
    tx: Sender<Job>,
    latest: Arc<AtomicU64>,
    activity: Arc<AtomicU64>,
    busy: Arc<AtomicU64>,
    flow: Arc<AnimFlow>,
    policy: Arc<RwLock<CachePolicy>>,
    pub events: Receiver<Event>,
}

impl Decoder {
    pub fn spawn(hwnd: HWND) -> Self {
        Self::spawn_with_policy(hwnd, CachePolicy::disabled())
    }

    pub fn spawn_with_policy(hwnd: HWND, policy: CachePolicy) -> Self {
        Self::spawn_impl(hwnd, policy, false)
    }

    /// 低优先级 + EcoQoS 后台解码线程（tile 环等）。
    pub fn spawn_background(hwnd: HWND, policy: CachePolicy) -> Self {
        Self::spawn_impl(hwnd, policy, true)
    }

    fn spawn_impl(hwnd: HWND, policy: CachePolicy, background: bool) -> Self {
        let (job_tx, job_rx) = channel::<Job>();
        let (evt_tx, evt_rx) = channel::<Event>();
        let latest = Arc::new(AtomicU64::new(0));
        let latest_for_worker = latest.clone();
        let activity = Arc::new(AtomicU64::new(0));
        let activity_for_worker = activity.clone();
        let flow = Arc::new(AnimFlow {
            gen: AtomicU64::new(0),
            cycle: std::sync::atomic::AtomicU32::new(0),
            ack: AtomicU64::new(0),
        });
        let flow_for_worker = flow.clone();
        let busy = Arc::new(AtomicU64::new(0));
        let busy_for_worker = busy.clone();
        let policy = Arc::new(RwLock::new(policy));
        let policy_for_worker = policy.clone();

        let hwnd_raw = hwnd.0 as isize;
        let job_tx_for_worker = job_tx.clone();
        std::thread::Builder::new()
            .name("wic-decode".into())
            .spawn(move || {
                let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                worker(
                    hwnd,
                    evt_tx,
                    job_rx,
                    latest_for_worker,
                    job_tx_for_worker,
                    policy_for_worker,
                    busy_for_worker,
                    background,
                    activity_for_worker,
                    flow_for_worker,
                );
            })
            .expect("spawn decode thread");

        Self {
            tx: job_tx,
            latest,
            activity,
            busy,
            flow,
            policy,
            events: evt_rx,
        }
    }

    pub fn set_cache_policy(&self, policy: CachePolicy) {
        if let Ok(mut p) = self.policy.write() {
            *p = policy;
        }
    }

    pub fn request(&self, path: PathBuf, gen: u64, max_side: u32, page: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        self.activity.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Job::Open {
            path,
            gen,
            max_side,
            page,
        });
    }

    /// 同一个文件换分辨率重新解码（放大后的精修）
    pub fn refine(&self, path: PathBuf, gen: u64, max_side: u32, page: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        self.activity.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Job::Refine {
            path,
            gen,
            max_side,
            page,
        });
    }

    /// 静态大图只解可见区域，max_side 是裁剪位图的长边上限。
    pub fn crop(&self, path: PathBuf, gen: u64, crop: CropRect, max_side: u32, page: u32) {
        self.latest.store(gen, Ordering::SeqCst);
        self.activity.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Job::Crop {
            path,
            gen,
            crop,
            max_side,
            page,
        });
    }

    /// 低内存/最小化时释放解码器会话里缓存的整图/基础像素。
    pub fn trim(&self) {
        let _ = self.tx.send(Job::Trim);
    }

    /// 告诉流式动画解码器当前播放到的帧，控制预解码窗口（约 4 帧）。
    pub fn anim_ack(&self, gen: u64, cycle: u32, index: u32) {
        self.flow.gen.store(gen, Ordering::SeqCst);
        self.flow.cycle.store(cycle, Ordering::SeqCst);
        self.flow.ack.store(index as u64, Ordering::SeqCst);
    }

    /// 有界环循环回到开头时，请求后台从文件流重新解码一轮。
    pub fn anim_restart(&self, gen: u64, cycle: u32) {
        self.flow.gen.store(gen, Ordering::SeqCst);
        self.flow.cycle.store(cycle, Ordering::SeqCst);
        self.flow.ack.store(0, Ordering::SeqCst);
    }

    pub fn is_latest(&self, gen: u64) -> bool {
        self.latest.load(Ordering::SeqCst) == gen
    }

    pub fn is_busy_for(&self, gen: u64) -> bool {
        self.busy.load(Ordering::SeqCst) == gen
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Quit);
    }
}

#[allow(clippy::too_many_arguments)]
fn worker(
    hwnd: HWND,
    tx: Sender<Event>,
    rx: Receiver<Job>,
    latest: Arc<AtomicU64>,
    job_tx: Sender<Job>,
    policy: Arc<RwLock<CachePolicy>>,
    busy: Arc<AtomicU64>,
    background: bool,
    activity: Arc<AtomicU64>,
    flow: Arc<AnimFlow>,
) {
    if background {
        crate::threading::background_current(true, true);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let mut session: Option<Session> = None;
    let factory: IWICImagingFactory =
        match unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) } {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.send(Event::Error {
                    gen: 0,
                    message: format!("{}: {e}", t("WIC 初始化失败", "WIC init failed")),
                });
                return;
            }
        };

    while let Ok(job) = rx.recv() {
        if let Job::Trim = job {
            if let Some(s) = session.as_mut() {
                s.full = None;
                s.base = None;
            }
            continue;
        }
        if let Job::CacheDone { gen } = job {
            if let Some(s) = session.as_mut() {
                if s.full.as_ref().map(|f| f.gen) == Some(gen) {
                    s.full = None;
                    crate::log::line("tile cache full buffer released");
                }
            }
            continue;
        }
        let (path, gen, max_side, refine, page, crop) = match job {
            Job::Open {
                path,
                gen,
                max_side,
                page,
            } => (path, gen, max_side, false, page, None),
            Job::Refine {
                path,
                gen,
                max_side,
                page,
            } => (path, gen, max_side, true, page, None),
            Job::Crop {
                path,
                gen,
                crop,
                max_side,
                page,
            } => (path, gen, max_side, false, page, Some(crop)),
            Job::CacheDone { .. } | Job::Trim | Job::Quit => break,
        };

        if latest.load(Ordering::SeqCst) != gen {
            continue;
        }
        busy.store(gen, Ordering::SeqCst);

        if crop.is_none() && !refine && page == 0 {
            if let Some(p) = decode_preview(&factory, &mut session, &path, gen) {
                if latest.load(Ordering::SeqCst) == gen {
                    let _ = tx.send(Event::Frame(p));
                    unsafe {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_FRAME_READY,
                            Default::default(),
                            Default::default(),
                        );
                    }
                }
            }
        }

        let policy_now = *policy.read().unwrap();
        let sample_ok = policy_now.enabled
            && crop.is_some()
            && page == 0
            && session.as_ref().and_then(|s| s.full.as_ref()).is_none()
            && crate::tilecache::lookup(&path, files::exif_orientation(&path)).is_none();
        if !refine && crop.is_none() && page == 0 {
            if let Some((mut frame, source)) = start_anim_stream(&factory, &path, max_side, gen) {
                if latest.load(Ordering::SeqCst) == gen {
                    frame.crop = None;
                    let meta = frame.anim_meta.clone().expect("anim meta");
                    let _ = tx.send(Event::Frame(frame));
                    post_frame_ready(hwnd);
                    run_anim_stream(hwnd, &tx, &latest, &flow, gen, source, &meta);
                }
                busy.store(0, Ordering::SeqCst);
                continue;
            }
        }
        let t_job = std::time::Instant::now();
        match decode_one(
            &factory,
            &mut session,
            &latest,
            &activity,
            &job_tx,
            &policy_now,
            DecodeRequest {
                path: &path,
                gen,
                max_side,
                refine,
                page,
                crop,
            },
        ) {
            Ok(mut frame) => {
                if latest.load(Ordering::SeqCst) == gen {
                    if crop.is_none()
                        && !refine
                        && page == 0
                        && !frame.preview
                        && frame.anim.is_none()
                        && (frame.disp_w as u64 * frame.disp_h as u64) >= policy_now.min_pixels
                    {
                        if let Some(s) = session.as_mut() {
                            if s.cacheable && s.base.is_none() {
                                s.base = Some(BaseFrame {
                                    data: frame.pixels.clone(),
                                    w: frame.width,
                                    h: frame.height,
                                });
                            }
                        }
                    }
                    frame.crop = crop;
                    let pixels = frame.disp_w as u64 * frame.disp_h as u64;
                    let _ = tx.send(Event::Frame(frame));
                    if sample_ok && pixels >= 1_000_000 && cache_load_ok(256 * 1024 * 1024) {
                        let _ = tx.send(Event::CacheSample {
                            class: cache_class(&path),
                            elapsed_ms: t_job.elapsed().as_millis().min(u32::MAX as u128) as u32,
                            pixels,
                        });
                    }
                }
            }
            Err(message) => {
                if latest.load(Ordering::SeqCst) == gen {
                    if crop.is_some() {
                        let _ = tx.send(Event::CropFailed { gen, message });
                    } else {
                        let _ = tx.send(Event::Error { gen, message });
                    }
                }
            }
        }

        // 先把刚解出的 crop 通知 UI，再切 tile；否则第一次 100% 会被
        // 312 个 JPEG 编码拖到十几秒后才上屏。
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_FRAME_READY,
                Default::default(),
                Default::default(),
            );
        }

        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_FRAME_READY,
                Default::default(),
                Default::default(),
            );
        }
        busy.store(0, Ordering::SeqCst);
    }
}

/// 从 JPEG 的 APP2 段里提取内嵌 ICC（WIC 的 GetColorContexts 不可靠）。
/// ICC 一定在 SOS 之前；只读文件头，避免为了一个 profile 把整张 300MB TIFF 读进来。
pub(crate) fn extract_icc(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(8 * 1024 * 1024)
        .read_to_end(&mut data)
        .ok()?;
    let mut chunks: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut i = 2usize;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = data[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            break;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 || i + 2 + len > data.len() {
            break;
        }
        if m == 0xE2 && len > 16 && &data[i + 4..i + 16] == b"ICC_PROFILE\0" {
            let seq = data[i + 16];
            let body = &data[i + 18..i + 2 + len];
            chunks.push((seq, body.to_vec()));
        }
        i += 2 + len;
    }
    if chunks.is_empty() {
        return None;
    }
    chunks.sort_by_key(|(seq, _)| *seq);
    let mut out = Vec::new();
    for (_, c) in chunks {
        out.extend_from_slice(&c);
    }
    Some(out)
}

/// 有些编码器（例如微信导出）把 JPEG 组件 ID 写成 0/1/2，
/// WIC 会因此跳过 YCbCr 转换，画面变暗发绿。这里把 ID 改回 1/2/3。
fn jpeg_component_ids(buf: &[u8]) -> Option<Vec<u8>> {
    let mut i = 2usize;
    while i + 10 < buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = buf[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        if (0xC0..=0xC2).contains(&m) {
            let n = buf[i + 9] as usize;
            let base = i + 10;
            if n == 0 || base + n * 3 > buf.len() {
                return None;
            }
            return Some((0..n).map(|k| buf[base + k * 3]).collect());
        }
        i += 2 + len;
    }
    None
}

fn patch_component_ids(buf: &mut [u8]) -> bool {
    let mut i = 2usize;
    while i + 10 < buf.len() {
        if buf[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = buf[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return false;
        }
        let len = u16::from_be_bytes([buf[i + 2], buf[i + 3]]) as usize;
        if len < 2 {
            return false;
        }
        if (0xC0..=0xC2).contains(&m) {
            let n = buf[i + 9] as usize;
            let base = i + 10;
            let mut changed = false;
            for k in 0..n {
                let id = base + k * 3;
                if id < buf.len() && buf[id] != (k as u8 + 1) {
                    buf[id] = k as u8 + 1;
                    changed = true;
                }
            }
            return changed;
        }
        i += 2 + len;
    }
    false
}

/// 如果组件 ID 不标准，读入整个文件、修正后从内存解码。
pub(crate) const RAW_NO_PREVIEW: &str = "RAW_NO_PREVIEW";

/// 解码器的生命周期容器。内联字节流的缓冲必须和 stream 一起活着。
#[derive(Clone)]
pub(crate) struct Opened {
    pub decoder: IWICBitmapDecoder,
    _stream: Option<IWICStream>,
    _data: Option<Arc<Vec<u8>>>,
}

/// 当前图片的 WIC 会话。progressive 的 fit 解码和后续全解共用同一 decoder，
/// 实测 28740x8169 的图第二次全解从 11.3s 降到 7.0s。
struct Session {
    path: PathBuf,
    size: u64,
    mtime: u64,
    cacheable: bool,
    opened: Opened,
    full: Option<FullPixels>,
    base: Option<BaseFrame>,
    icc: Option<Option<Vec<u8>>>,
}

struct BaseFrame {
    data: Arc<Vec<u8>>,
    w: u32,
    h: u32,
}

struct FullPixels {
    path: PathBuf,
    w: u32,
    gen: u64,
    cmyk: bool,
    icc: Option<Vec<u8>>,
    data: Arc<Vec<u8>>,
}

fn file_stamp(path: &std::path::Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some((m.len(), mtime))
}

fn ensure_session(
    factory: &IWICImagingFactory,
    session: &mut Option<Session>,
    path: &std::path::Path,
) -> std::result::Result<(Opened, bool), String> {
    let (size, mtime) = file_stamp(path).ok_or_else(|| t("文件不存在或无法读取", "File not found or unreadable").to_string())?;
    let reuse = session
        .as_ref()
        .map(|s| s.path == path && s.size == size && s.mtime == mtime)
        .unwrap_or(false);
    if !reuse {
        let opened = open_decoder(factory, path)?;
        *session = Some(Session {
            path: path.to_path_buf(),
            size,
            mtime,
            cacheable: jpeg_is_progressive(path) || is_tiff(path) || is_static_png(path),
            opened,
            full: None,
            base: None,
            icc: None,
        });
    }
    let s = session.as_ref().expect("session");
    Ok((s.opened.clone(), s.cacheable))
}

fn open_decoder_bytes(
    factory: &IWICImagingFactory,
    origin: &std::path::Path,
    data: Vec<u8>,
) -> std::result::Result<Opened, String> {
    unsafe {
        let stream = factory.CreateStream().map_err(|e| e.to_string())?;
        stream
            .InitializeFromMemory(&data)
            .map_err(|e| format!("{}: {e}", t("流初始化失败", "Stream init failed")))?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| codec_hint(origin, format!("{}: {e}", t("打开失败", "Open failed"))))?;
        Ok(Opened {
            decoder,
            _stream: Some(stream),
            _data: Some(Arc::new(data)),
        })
    }
}

pub(crate) fn open_decoder(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
) -> std::result::Result<Opened, String> {
    // RAW：只喂内嵌 JPEG 预览给 WIC。这样不会触发完整 RAW 解码，
    // 也不会出现“先正常、一秒后变紫”的 RAW 渲染层。
    if crate::raw::is_raw(path) {
        let bytes = crate::raw::preview_jpeg(path).ok_or_else(|| RAW_NO_PREVIEW.to_string())?;
        return open_decoder_bytes(factory, path, bytes);
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut head = [0u8; 4096];
    let n = std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or(0);

    // 只有 JPEG 才做组件 ID 修补。PNG 压缩数据里也可能出现 0xFFC0，
    // 误判会把图片字节改坏（snakeRoyale-17.png 就是一例）。
    let is_jpeg = n >= 2 && head[0] == 0xFF && head[1] == 0xD8;
    let weird = is_jpeg
        && jpeg_component_ids(&head[..n])
            .map(|ids| ids != (1..=ids.len() as u8).collect::<Vec<_>>())
            .unwrap_or(false);

    unsafe {
        if weird {
            let mut bytes = std::fs::read(path)
                .map_err(|e| format!("{}: {e}", t("读取失败", "Read failed")))?;
            patch_component_ids(&mut bytes);
            crate::log::line("jpeg component ids patched");
            return open_decoder_bytes(factory, path, bytes);
        }
        let decoder = factory
            .CreateDecoderFromFilename(
                windows::core::PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| codec_hint(path, format!("{}: {e}", t("打开失败", "Open failed"))))?;
        Ok(Opened {
            decoder,
            _stream: None,
            _data: None,
        })
    }
}

/// 给缺少系统 codec 的格式一个可操作的提示。
fn codec_hint(path: &std::path::Path, message: String) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "webp" => format!("{message}（需要 WebP Image Extension）"),
        "heic" | "heif" => format!("{message}（需要 HEIF Image Extensions）"),
        "avif" => format!("{message}（需要 AVIF / AV1 扩展）"),
        "psd" | "psb" => format!("{message}（PSD 暂不支持，请导出为 PNG 或 TIFF）"),
        "jxl" => format!("{message}（需要 JPEG XL 扩展）"),
        _ => message,
    }
}

/// 从解码器的内嵌缩略图生成占位帧。失败返回 None（那就直接等主图）。
/// 检测并裁掉缩略图里烘焙的黑边（相机常见：4:3 画布 + 3:2 图像）。
fn crop_bars(buf: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let dark_row = |y: u32| -> bool {
        (0..w).all(|x| {
            let i = ((y * w + x) * 4) as usize;
            buf[i + 3] >= 16 && buf[i] < 40 && buf[i + 1] < 40 && buf[i + 2] < 40
        })
    };
    let dark_col = |x: u32| -> bool {
        (0..h).all(|y| {
            let i = ((y * w + x) * 4) as usize;
            buf[i + 3] >= 16 && buf[i] < 40 && buf[i + 1] < 40 && buf[i + 2] < 40
        })
    };

    let mut top = 0;
    while top < h / 2 && dark_row(top) {
        top += 1;
    }
    let mut bottom = h;
    while bottom > h / 2 && dark_row(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0;
    while left < w / 2 && dark_col(left) {
        left += 1;
    }
    let mut right = w;
    while right > w / 2 && dark_col(right - 1) {
        right -= 1;
    }

    let (bw, bh) = (right - left, bottom - top);
    if bw < w / 3 || bh < h / 3 {
        // 裁得太狠，说明判断错了，保持原样
        return (buf.to_vec(), w, h);
    }
    if bw == w && bh == h {
        return (buf.to_vec(), w, h);
    }

    let mut out = vec![0u8; (bw * bh * 4) as usize];
    for y in 0..bh {
        let src = (((top + y) * w + left) * 4) as usize;
        let dst = (y * bw * 4) as usize;
        out[dst..dst + (bw * 4) as usize].copy_from_slice(&buf[src..src + (bw * 4) as usize]);
    }
    (out, bw, bh)
}

/// 预览帧太小，直接放大是"大马赛克"。先做两遍盒式模糊再交给 GPU 拉伸。
fn blur_preview(buf: &mut [u8], w: usize, h: usize, radius: i32) {
    if radius <= 0 || w < 3 || h < 3 {
        return;
    }
    let mut tmp = vec![0u8; buf.len()];
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 4];
                let mut n = 0u32;
                for d in -radius..=radius {
                    let xx = x as i32 + d;
                    if xx < 0 || xx >= w as i32 {
                        continue;
                    }
                    let i = (y * w + xx as usize) * 4;
                    acc[0] += buf[i] as u32;
                    acc[1] += buf[i + 1] as u32;
                    acc[2] += buf[i + 2] as u32;
                    acc[3] += buf[i + 3] as u32;
                    n += 1;
                }
                let o = (y * w + x) * 4;
                tmp[o] = (acc[0] / n) as u8;
                tmp[o + 1] = (acc[1] / n) as u8;
                tmp[o + 2] = (acc[2] / n) as u8;
                tmp[o + 3] = (acc[3] / n) as u8;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 4];
                let mut n = 0u32;
                for d in -radius..=radius {
                    let yy = y as i32 + d;
                    if yy < 0 || yy >= h as i32 {
                        continue;
                    }
                    let i = (yy as usize * w + x) * 4;
                    acc[0] += tmp[i] as u32;
                    acc[1] += tmp[i + 1] as u32;
                    acc[2] += tmp[i + 2] as u32;
                    acc[3] += tmp[i + 3] as u32;
                    n += 1;
                }
                let o = (y * w + x) * 4;
                buf[o] = (acc[0] / n) as u8;
                buf[o + 1] = (acc[1] / n) as u8;
                buf[o + 2] = (acc[2] / n) as u8;
                buf[o + 3] = (acc[3] / n) as u8;
            }
        }
    }
}

fn decode_preview(
    factory: &IWICImagingFactory,
    session: &mut Option<Session>,
    path: &std::path::Path,
    gen: u64,
) -> Option<Frame> {
    let rotate = crate::rotate::probe(path);
    let mut known: Option<(u32, u32, u16, u32)> = None;
    unsafe {
        if let Ok((opened, _)) = ensure_session(factory, session, path) {
            let decoder = &opened.decoder;
            if let Ok(frame) = decoder.GetFrame(0) {
                let mut sw = 0u32;
                let mut sh = 0u32;
                let _ = frame.GetSize(&mut sw, &mut sh);
                if sw > 0 && sh > 0 {
                    let orientation = if crate::raw::is_raw(path) {
                        crate::raw::orientation(path)
                    } else {
                        files::exif_orientation(path)
                    };
                    let count = decoder.GetFrameCount().unwrap_or(1).max(1);
                    known = Some((sw, sh, orientation, count));
                    let (dw, dh) = if orientation >= 5 { (sh, sw) } else { (sw, sh) };

                    if let Ok(thumb) = frame.GetThumbnail() {
                        let mut tw = 0u32;
                        let mut th = 0u32;
                        let _ = thumb.GetSize(&mut tw, &mut th);
                        if tw > 0 && th > 0 {
                            // CMYK 缩略图少见且转换复杂，直接跳过
                            let cmyk = thumb
                                .GetPixelFormat()
                                .map(|g| g == GUID_WICPixelFormat32bppCMYK)
                                .unwrap_or(false);
                            if !cmyk {
                                if let Some(mut buf) = thumb_to_pixels(factory, &thumb, tw, th) {
                                    if alpha_capable(path) && !has_alpha_px(&buf) {
                                        // 透明图拿到了不透明缩略图：宁可不显示，
                                        // 也不要用黑底假预览闪一下。
                                        return None;
                                    }
                                    // EXIF 缩略图同样带方向标记，先转正
                                    let (b, ow, oh) = apply_orientation(buf, tw, th, orientation);
                                    buf = b;
                                    // 相机缩略图常见 4:3 画布 + 3:2 图像 + 黑边
                                    let (mut buf, tw, th) = crop_bars(&buf, ow, oh);
                                    let has_alpha = has_alpha_px(&buf);
                                    // 按宽度取模糊半径：160px 的缩略图模糊 2-3 像素
                                    let radius = ((tw / 64) as i32).clamp(1, 6);
                                    blur_preview(&mut buf, tw as usize, th as usize, radius);
                                    crate::log::line(&format!(
                                        "preview {}x{} (crop {}x{}) blur={} for {}x{}",
                                        tw, th, ow, oh, radius, dw, dh
                                    ));
                                    return Some(Frame {
                                        gen,
                                        refine: false,
                                        preview: true,
                                        width: tw,
                                        height: th,
                                        disp_w: dw,
                                        disp_h: dh,
                                        full_side: sw.max(sh),
                                        has_alpha,
                                        anim: None,
                                        anim_meta: None,
                                        page: 0,
                                        pages: count,
                                        rotate,
                                        crop: None,
                                        pixels: Arc::new(buf),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // WIC 没有内嵌缩略图（大型 TIFF 很常见）或 CR2 没有预览时，
    // 用 Explorer 已经缓存的缩略图兜底；INCACHEONLY，没缓存就快速失败。
    shell_preview_frame(path, gen, known)
}

unsafe fn thumb_to_pixels(
    factory: &IWICImagingFactory,
    thumb: &IWICBitmapSource,
    tw: u32,
    th: u32,
) -> Option<Vec<u8>> {
    let converter = factory.CreateFormatConverter().ok()?;
    converter
        .Initialize(
            thumb,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            Default::default(),
        )
        .ok()?;
    let stride = tw * 4;
    let mut buf = crate::bufpool::acquire((stride * th) as usize);
    converter
        .CopyPixels(std::ptr::null(), stride, &mut buf)
        .ok()?;
    Some(buf)
}

fn shell_preview_frame(
    path: &std::path::Path,
    gen: u64,
    known: Option<(u32, u32, u16, u32)>,
) -> Option<Frame> {
    let thumb = crate::shellthumb::cached(path, 1024)?;
    let (mut buf, w, h) = (thumb.pixels, thumb.width, thumb.height);
    if w == 0 || h == 0 {
        return None;
    }
    let has_alpha = has_alpha_px(&buf);
    if alpha_capable(path) && !has_alpha {
        return None;
    }
    let (dw, dh, _orientation, pages) = match known {
        Some((sw, sh, o, count)) => (
            if o >= 5 { sh } else { sw },
            if o >= 5 { sw } else { sh },
            o,
            count,
        ),
        None => (w, h, 1, 1),
    };
    // Shell 已经按 Explorer 的方向生成好了，不再套 EXIF 方向。
    let radius = ((w / 256) as i32).clamp(1, 2);
    blur_preview(&mut buf, w as usize, h as usize, radius);
    crate::log::line(&format!("shell preview {}x{} for {}x{}", w, h, dw, dh));
    Some(Frame {
        gen,
        refine: false,
        preview: true,
        width: w,
        height: h,
        disp_w: dw,
        disp_h: dh,
        full_side: dw.max(dh),
        has_alpha,
        anim: None,
        anim_meta: None,
        page: 0,
        pages,
        rotate: crate::rotate::Support::Unknown,
        crop: None,
        pixels: Arc::new(buf),
    })
}

/// JPEG 没有 alpha 通道；其他格式扫一遍，避免给不透明图白画背景。
fn alpha_capable(path: &std::path::Path) -> bool {
    if crate::raw::is_raw(path) {
        return false;
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
    {
        Some(e) => !matches!(e.as_str(), "jpg" | "jpeg" | "jpe" | "jfif"),
        None => true,
    }
}

fn has_alpha_px(buf: &[u8]) -> bool {
    crate::simd::has_non_opaque_px(buf)
}

/// 显示方向裁剪矩形 -> 文件原始方向裁剪矩形。所有 EXIF 方向都是轴对齐变换，
/// 所以反变换后仍是一个精确矩形。
fn source_crop(c: CropRect, sw: u32, sh: u32, orientation: u16) -> CropRect {
    let x0 = c.x as f64;
    let y0 = c.y as f64;
    let x1 = (c.x + c.w) as f64;
    let y1 = (c.y + c.h) as f64;
    let map = |x: f64, y: f64| -> (f64, f64) {
        let swf = sw as f64;
        let shf = sh as f64;
        match orientation {
            2 => (swf - x, y),
            3 => (swf - x, shf - y),
            4 => (x, shf - y),
            5 => (y, x),
            6 => (y, shf - x),
            7 => (swf - y, shf - x),
            8 => (swf - y, x),
            _ => (x, y),
        }
    };
    let pts = [map(x0, y0), map(x1, y0), map(x0, y1), map(x1, y1)];
    let minx = pts
        .iter()
        .map(|p| p.0)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0);
    let miny = pts
        .iter()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0);
    let maxx = pts
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(sw as f64);
    let maxy = pts
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(sh as f64);
    CropRect {
        x: minx as u32,
        y: miny as u32,
        w: ((maxx - minx).max(1.0)) as u32,
        h: ((maxy - miny).max(1.0)) as u32,
    }
}

#[derive(Clone, Copy)]
struct FrameSrc<'a> {
    orientation: u16,
    sw: u32,
    sh: u32,
    page: u32,
    pages: u32,
    rotate: crate::rotate::Support,
    path: &'a std::path::Path,
}

fn frame_from_pixels(
    gen: u64,
    refine: bool,
    buf: Vec<u8>,
    w: u32,
    h: u32,
    src: &FrameSrc,
) -> Frame {
    let FrameSrc {
        orientation,
        sw,
        sh,
        page,
        pages,
        rotate,
        path,
    } = *src;
    let (buf, dw, dh) = apply_orientation(buf, w, h, orientation);
    Frame {
        gen,
        refine,
        preview: false,
        width: dw,
        height: dh,
        disp_w: if orientation >= 5 { sh } else { sw },
        disp_h: if orientation >= 5 { sw } else { sh },
        full_side: sw.max(sh),
        has_alpha: alpha_capable(path) && has_alpha_px(&buf),
        anim: None,
        anim_meta: None,
        page,
        pages,
        rotate,
        crop: None,
        pixels: Arc::new(buf),
    }
}

fn is_static_png(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("png"))
        .unwrap_or(false)
        && !crate::apng::is_apng(path)
}

fn is_tiff(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("tif") | Some("tiff")
    )
}

fn jpeg_is_progressive(path: &std::path::Path) -> bool {
    static CACHE: std::sync::OnceLock<crate::probe::Cache<bool>> = std::sync::OnceLock::new();
    crate::probe::cached(&CACHE, path, || jpeg_is_progressive_uncached(path))
}

fn jpeg_is_progressive_uncached(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = vec![0u8; 2 * 1024 * 1024];
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let n = f.read(&mut head).unwrap_or(0);
    let head = &head[..n];
    if head.len() < 4 || head[0] != 0xFF || head[1] != 0xD8 {
        return false;
    }
    let mut i = 2usize;
    while i + 4 <= head.len() {
        if head[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = head[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return false;
        }
        let len = u16::from_be_bytes([head[i + 2], head[i + 3]]) as usize;
        if len < 2 || i + 2 + len > head.len() {
            return false;
        }
        // SOF2/6/10/14 = progressive (Huffman / arithmetic)
        if matches!(m, 0xC2 | 0xC6 | 0xCA | 0xCE) {
            return true;
        }
        i += 2 + len;
    }
    false
}

struct DecodeRequest<'a> {
    path: &'a std::path::Path,
    gen: u64,
    max_side: u32,
    refine: bool,
    page: u32,
    crop: Option<CropRect>,
}

fn decode_one(
    factory: &IWICImagingFactory,
    session: &mut Option<Session>,
    latest: &Arc<AtomicU64>,
    activity: &Arc<AtomicU64>,
    job_tx: &Sender<Job>,
    cache_policy: &CachePolicy,
    req: DecodeRequest,
) -> std::result::Result<Frame, String> {
    let DecodeRequest {
        path,
        gen,
        max_side,
        refine,
        page,
        crop,
    } = req;
    let t_all = std::time::Instant::now();
    if std::fs::metadata(path).is_err() {
        return Err(t("文件不存在或无法读取", "File not found or unreadable").into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let is_svg = matches!(ext.as_str(), "svg" | "svgz");
    // CR2 走的是内嵌 JPEG，DCT 分级裁剪同样适用。
    let is_jpeg =
        matches!(ext.as_str(), "jpg" | "jpeg" | "jpe" | "jfif") || crate::raw::is_raw(path);
    let is_tiff = matches!(ext.as_str(), "tif" | "tiff");
    let is_png = ext == "png" && !crate::apng::is_apng(path);

    if path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with("._"))
        .unwrap_or(false)
    {
        return Err(t(
            "这是 macOS 元数据文件，不是图片",
            "This is a macOS metadata file, not an image",
        )
        .into());
    }

    if crop.is_some() {
        let is_anim =
            ext == "gif" || (matches!(ext.as_str(), "png" | "apng") && crate::apng::is_apng(path));
        if is_svg || is_anim {
            return Err(t(
                "该格式不支持视口裁剪",
                "crop is not supported for this format",
            )
            .into());
        }
    }
    if is_svg {
        let img = crate::svg::decode(path, max_side, factory)?;
        crate::log::line(&format!(
            "svg raster {}x{} disp {}x{}",
            img.width, img.height, img.disp_w, img.disp_h
        ));
        return Ok(Frame {
            gen,
            refine,
            preview: false,
            width: img.width,
            height: img.height,
            disp_w: img.disp_w,
            disp_h: img.disp_h,
            full_side: img.disp_w.max(img.disp_h),
            has_alpha: true,
            anim: None,
            anim_meta: None,
            page: 0,
            pages: 1,
            rotate: crate::rotate::Support::UnsupportedFormat,
            crop: None,
            pixels: Arc::new(img.pixels),
        });
    }

    // APNG：自己解动画；不支持的特性退回 WIC 静态 PNG
    if !refine && matches!(ext.as_str(), "png" | "apng") && crate::apng::is_apng(path) {
        match crate::apng::decode(path, max_side) {
            Ok(a) => {
                let pixels = Arc::new(a.frames[0].clone());
                crate::log::line(&format!(
                    "apng frames={} loops={} {}x{} -> {}x{}",
                    a.frames.len(),
                    a.loops,
                    a.disp_w,
                    a.disp_h,
                    a.width,
                    a.height
                ));
                return Ok(Frame {
                    gen,
                    refine: false,
                    preview: false,
                    width: a.width,
                    height: a.height,
                    disp_w: a.disp_w,
                    disp_h: a.disp_h,
                    full_side: a.disp_w.max(a.disp_h),
                    has_alpha: a.has_alpha,
                    anim: Some(a),
                    anim_meta: None,
                    page: 0,
                    pages: 1,
                    rotate: crate::rotate::Support::UnsupportedFormat,
                    crop: None,
                    pixels,
                });
            }
            Err(e) => crate::log::line(&format!("apng failed, static fallback: {e}")),
        }
    }

    // GIF 动画：自己合成帧；失败则退回 WIC 静态首帧
    if !refine && ext == "gif" {
        match crate::gif::decode(path, max_side) {
            Ok(a) => {
                let pixels = Arc::new(a.frames[0].clone());
                crate::log::line(&format!(
                    "gif frames={} loops={} {}x{} -> {}x{}",
                    a.frames.len(),
                    a.loops,
                    a.disp_w,
                    a.disp_h,
                    a.width,
                    a.height
                ));
                return Ok(Frame {
                    gen,
                    refine: false,
                    preview: false,
                    width: a.width,
                    height: a.height,
                    disp_w: a.disp_w,
                    disp_h: a.disp_h,
                    full_side: a.disp_w.max(a.disp_h),
                    has_alpha: a.has_alpha,
                    anim: Some(a),
                    anim_meta: None,
                    page: 0,
                    pages: 1,
                    rotate: crate::rotate::Support::UnsupportedFormat,
                    crop: None,
                    pixels,
                });
            }
            Err(e) => crate::log::line(&format!("gif anim failed, static fallback: {e}")),
        }
    }

    // 在 WIC 打开文件之前探测旋转权限：WIC 的共享模式可能不允许再以写方式打开。
    let rotate = if crop.is_none() && !refine {
        crate::rotate::probe(path)
    } else {
        crate::rotate::Support::Unknown
    };

    let (opened, cacheable) = match ensure_session(factory, session, path) {
        Ok(o) => o,
        Err(e) if crate::raw::is_raw(path) && e == RAW_NO_PREVIEW => {
            return Err(t("该 RAW 没有可用预览", "No embedded preview in this RAW").into());
        }
        Err(e) => return Err(e),
    };
    let decoder = &opened.decoder;

    unsafe {
        let page_count = decoder.GetFrameCount().unwrap_or(1).max(1);
        let page = page.min(page_count - 1);
        let frame = decoder
            .GetFrame(page)
            .map_err(|e| format!("{}: {e}", t("读取帧失败", "Frame read failed")))?;
        let t_open = t_all.elapsed();

        let mut sw = 0u32;
        let mut sh = 0u32;
        let _ = frame.GetSize(&mut sw, &mut sh);
        if sw == 0 || sh == 0 {
            return Err(t("图像尺寸为 0", "Image size is 0").into());
        }

        let orientation = if crate::raw::is_raw(path) {
            crate::raw::orientation(path)
        } else {
            files::exif_orientation(path)
        };
        let (disp_w, disp_h) = if orientation >= 5 { (sh, sw) } else { (sw, sh) };
        let frame_src = FrameSrc {
            orientation,
            sw,
            sh,
            page,
            pages: page_count,
            rotate,
            path,
        };

        // 有 base 缓存时，第二次打开 fit 直接读小图，不再走 progressive 解码。
        if crop.is_none()
            && !refine
            && page == 0
            && cacheable
            && (sw as u64 * sh as u64) >= 50_000_000
        {
            if let Some(entry) = crate::tilecache::lookup(path, orientation) {
                if let Some((pixels, bw, bh)) = crate::tilecache::load_base(factory, &entry) {
                    let scale = (max_side as f64 / bw.max(bh) as f64).min(1.0);
                    let tw2 = ((bw as f64 * scale).round() as u32).max(1);
                    let th2 = ((bh as f64 * scale).round() as u32).max(1);
                    if let Ok((out, ow, oh)) = scale_bgra(factory, &pixels, bw, bh, tw2, th2) {
                        crate::tilecache::touch(&entry);
                        crate::log::line(&format!(
                            "tile cache base {}x{} -> {}x{}",
                            bw, bh, ow, oh
                        ));
                        return Ok(frame_from_pixels(
                            gen,
                            refine,
                            out,
                            ow,
                            oh,
                            &FrameSrc {
                                orientation: 1,
                                sw: entry.disp_w,
                                sh: entry.disp_h,
                                page,
                                pages: 1,
                                rotate,
                                path,
                            },
                        ));
                    }
                }
            }
        }

        // 把显示方向裁剪矩形映射回文件原始方向，WIC 只认原始方向。
        let src_crop = match crop {
            Some(c) => {
                if c.w == 0
                    || c.h == 0
                    || c.x as u64 + c.w as u64 > disp_w as u64
                    || c.y as u64 + c.h as u64 > disp_h as u64
                {
                    return Err(t("裁剪区域越界", "crop rect is out of bounds").into());
                }
                Some(source_crop(c, sw, sh, orientation))
            }
            None => None,
        };

        let max_side = max_side.max(64);
        let (src_w, src_h) = src_crop.map(|c| (c.w, c.h)).unwrap_or((sw, sh));
        let scale = (max_side as f64 / src_w.max(src_h) as f64).min(1.0);
        let tw = ((src_w as f64 * scale).round() as u32).max(1);
        let th = ((src_h as f64 * scale).round() as u32).max(1);

        let is_cmyk = frame
            .GetPixelFormat()
            .map(|g| g == GUID_WICPixelFormat32bppCMYK)
            .unwrap_or(false);
        // ICC 只对 CMYK 有意义；非 JPEG 不要整文件扫描，TIFF 直接读 ICC tag。
        let icc = if is_cmyk {
            let cached = session.as_ref().and_then(|s| s.icc.clone());
            if let Some(v) = cached {
                v
            } else {
                let v = if is_jpeg {
                    extract_icc(path)
                } else {
                    crate::raw::tiff_icc(path)
                };
                if let Some(s) = session.as_mut() {
                    s.icc = Some(v.clone());
                }
                v
            }
        } else {
            None
        };

        // 大 progressive JPEG / 超大 TIFF：第一次 100% crop 时全解一次并切 tile；
        // 后续 crop 直接读缓存。缓存只用于屏幕显示，打印仍走原图。
        let cache_pixels = sw as u64 * sh as u64;
        let cache_class = cache_class(path);
        if let Some(c) = src_crop.filter(|_| cacheable && page == 0) {
            if let Some(full) = session.as_ref().and_then(|s| s.full.as_ref()) {
                if full.gen == gen && full.path == path {
                    let region = crop_region(&full.data, full.w, c.x, c.y, c.w, c.h);
                    let crop_px = if full.cmyk {
                        cmyk_to_bgra(full.icc.as_deref(), &region, c.w, c.h).ok()
                    } else {
                        Some(region)
                    };
                    if let Some(crop_px) = crop_px {
                        if let Ok((out, ow, oh)) =
                            scale_bgra(factory, &crop_px, c.w, c.h, tw, th)
                        {
                            crate::log::line(&format!(
                                "full session crop {}x{} at {},{}",
                                c.w, c.h, c.x, c.y
                            ));
                            return Ok(frame_from_pixels(
                                gen,
                                refine,
                                out,
                                ow,
                                oh,
                                &frame_src,
                            ));
                        }
                    }
                }
            }
            if let Some(entry) = crate::tilecache::lookup(path, orientation) {
                if let Some((buf, cw, ch)) = crate::tilecache::load_crop(factory, &entry, c) {
                    if let Ok((out, ow, oh)) = scale_bgra(factory, &buf, cw, ch, tw, th) {
                        crate::tilecache::touch(&entry);
                        crate::log::line(&format!(
                            "tile cache hit {}x{} -> {}x{} at {},{}",
                            cw, ch, ow, oh, c.x, c.y
                        ));
                        return Ok(frame_from_pixels(
                            gen,
                            refine,
                            out,
                            ow,
                            oh,
                            &frame_src,
                        ));
                    }
                }
            }

            let cache_due = cache_policy.should_cache(cache_class, cache_pixels);
            let cache_mem = cache_pixels
                .saturating_mul(4)
                .saturating_add(768 * 1024 * 1024);
            let cache_load = cache_due && cache_load_ok(cache_mem);
            if !cache_due {
                crate::log::line("tile cache deferred: estimate below threshold");
            } else if !cache_load {
                crate::log::line("tile cache deferred: system busy or low memory");
            }
            if cache_load {
                let fmt = if is_cmyk {
                    GUID_WICPixelFormat32bppCMYK
                } else {
                    GUID_WICPixelFormat32bppPBGRA
                };
                let stride = sw * 4;
                let mut full = crate::bufpool::acquire((stride * sh) as usize);
                let t_full = std::time::Instant::now();
                let mut full_ok = false;
                if let Ok(t) =
                    frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>()
                {
                    full_ok = t
                        .CopyPixels(
                            std::ptr::null(),
                            sw,
                            sh,
                            &fmt,
                            windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                            stride,
                            &mut full,
                        )
                        .is_ok();
                }
                if !full_ok {
                    // TIFF 往往没有 IWICBitmapSourceTransform；直接按源尺寸
                    // CopyPixels 也能拿到全图。
                    if let Ok(src) = frame.cast::<IWICBitmapSource>() {
                        full_ok = src
                            .CopyPixels(std::ptr::null(), stride, &mut full)
                            .is_ok();
                    }
                }
                if !full_ok {
                    crate::log::line("tile cache full decode failed");
                } else {
                    crate::log::line(&format!(
                        "tile cache full decode {:?} {}x{}",
                        t_full.elapsed(),
                        sw,
                        sh
                    ));
                }
                let alpha = full_ok
                    && !is_cmyk
                    && ((is_tiff || is_png) && has_alpha_px(&full));
                if full_ok {
                    let region = crop_region(&full, sw, c.x, c.y, c.w, c.h);
                    let crop_px = if is_cmyk {
                        cmyk_to_bgra(icc.as_deref(), &region, c.w, c.h).ok()
                    } else {
                        Some(region)
                    };
                    if let Some(crop_px) = crop_px {
                        if let Ok((out, ow, oh)) = scale_bgra(factory, &crop_px, c.w, c.h, tw, th) {
                            // 全图留在内存里供后续 crop 直接切片；tile 编码
                            // 放到独立线程，解码线程继续响应平移。
                            let full = Arc::new(full);
                            if let Some(sess) = session.as_mut() {
                                sess.full = Some(FullPixels {
                                    path: path.to_path_buf(),
                                    w: sw,
                                    gen,
                                    cmyk: is_cmyk,
                                    icc: icc.clone(),
                                    data: full.clone(),
                                });
                            }
                            let path_build = path.to_path_buf();
                            let icc_build = icc.clone();
                            let latest_build = latest.clone();
                            let activity_build = activity.clone();
                            let job_tx_build = job_tx.clone();
                            let full_build = full.clone();
                            let hot = source_crop(c, sw, sh, orientation);
                            let base_build = session
                                .as_ref()
                                .and_then(|s| s.base.as_ref())
                                .map(|b| (b.data.clone(), b.w, b.h));
                            std::thread::Builder::new()
                                .name("tile-cache-build".into())
                                .spawn(move || {
                                    crate::threading::background_current(true, true);
                                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                                    let factory = CoCreateInstance(
                                        &CLSID_WICImagingFactory,
                                        None,
                                        CLSCTX_INPROC_SERVER,
                                    );
                                    let Ok(factory) = factory else {
                                        let _ = job_tx_build.send(Job::CacheDone { gen });
                                        return;
                                    };
                                    // 等用户停留稳定（~650ms 无新解码/交互请求）再开始后台切全图，
                                    // 并优先构建当前视口热区；切图/旋转/文件变化 latest 改变立即中止。
                                    let mut last_act = activity_build.load(Ordering::Relaxed);
                                    let mut stable_since = std::time::Instant::now();
                                    loop {
                                        std::thread::sleep(std::time::Duration::from_millis(50));
                                        if latest_build.load(Ordering::SeqCst) != gen {
                                            let _ = job_tx_build.send(Job::CacheDone { gen });
                                            return;
                                        }
                                        let a = activity_build.load(Ordering::Relaxed);
                                        if a != last_act {
                                            last_act = a;
                                            stable_since = std::time::Instant::now();
                                        }
                                        if stable_since.elapsed() >= std::time::Duration::from_millis(650) {
                                            break;
                                        }
                                    }
                                    let t = std::time::Instant::now();
                                    let cmyk_build = if is_cmyk {
                                        CmykConverter::new(icc_build.as_deref())
                                            .ok()
                                            .map(std::sync::Mutex::new)
                                    } else {
                                        None
                                    };
                                    let ok = crate::tilecache::build(
                                        &factory,
                                        &crate::tilecache::BuildSpec {
                                            path: &path_build,
                                            orientation,
                                            w: sw,
                                            h: sh,
                                            gen,
                                            alpha,
                                            base: base_build
                                                .as_ref()
                                                .map(|(a, bw, bh)| (a.as_slice(), *bw, *bh)),
                                            hot: Some(hot),
                                        },
                                        &latest_build,
                                        |x, y, cw, ch| {
                                            let region =
                                                crop_region(&full_build, sw, x, y, cw, ch);
                                            if is_cmyk {
                                                cmyk_build.as_ref().map(|c| {
                                                    c.lock()
                                                        .unwrap_or_else(|e| e.into_inner())
                                                        .convert(&region)
                                                })
                                            } else {
                                                Some(region)
                                            }
                                        },
                                    );
                                    crate::log::line(&format!(
                                        "tile cache build ok={} in {:?}",
                                        ok,
                                        t.elapsed()
                                    ));
                                    if ok {
                                        crate::tilecache::cleanup();
                                    }
                                    let _ = job_tx_build.send(Job::CacheDone { gen });
                                })
                                .ok();
                            return Ok(frame_from_pixels(
                                gen,
                                refine,
                                out,
                                ow,
                                oh,
                                &frame_src,
                            ));
                        }
                    }
                }
            }
        }

        // 动画 WebP：WIC 已经能逐帧取，自己缓存并按 ANMF duration 播放，
        // 不引入 libwebp。只有首帧（page 0）触发一次性加载。
        if !refine && crop.is_none() && ext == "webp" && page_count > 1 && page == 0 {
            if let Some(anim) = decode_webp_anim(
                factory,
                decoder,
                page_count,
                max_side,
                path,
                rotate,
            ) {
                crate::log::line(&format!(
                    "webp anim frames={} loops={}",
                    anim.frames.len(),
                    anim.loops
                ));
                let first_pixels = Arc::new(anim.frames[0].clone());
                return Ok(Frame {
                    gen,
                    refine: false,
                    preview: false,
                    width: anim.width,
                    height: anim.height,
                    disp_w: anim.disp_w,
                    disp_h: anim.disp_h,
                    full_side: anim.disp_w.max(anim.disp_h),
                    has_alpha: anim.has_alpha,
                    anim: Some(anim),
                    anim_meta: None,
                    page: 0,
                    pages: 1,
                    rotate,
                    crop: None,
                    pixels: first_pixels,
                });
            }
        }

        // DCT 分级解码只对 JPEG 有意义，其他格式走通用缩放路径
        if !is_cmyk && is_jpeg {
            if let Ok(t) =
                frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>()
            {
                let (mut w, mut h) = (tw, th);
                let mut closest_ok = src_crop.is_some();
                if src_crop.is_none() && t.GetClosestSize(&mut w, &mut h).is_ok() && w > 0 && h > 0
                {
                    closest_ok = true;
                    // 如果返回的尺寸比请求大很多（JPEG 只会给 1/1、1/2、1/4、1/8），
                    // 往下问一档，避免为了接近 2880 而解全尺寸
                    if w > tw + tw / 2 {
                        let (mut w2, mut h2) = (tw * 3 / 4, th * 3 / 4);
                        if t.GetClosestSize(&mut w2, &mut h2).is_ok() && w2 > 0 && w2 < w {
                            w = w2;
                            h = h2;
                        }
                    }
                }
                if closest_ok {
                    let wic_rect = src_crop.map(|c| WICRect {
                        X: c.x as i32,
                        Y: c.y as i32,
                        Width: c.w as i32,
                        Height: c.h as i32,
                    });
                    let prc = wic_rect
                        .as_ref()
                        .map(|r| r as *const WICRect)
                        .unwrap_or(std::ptr::null());
                    let stride = w * 4;
                    let mut buf = crate::bufpool::acquire((stride * h) as usize);
                    let fmt = GUID_WICPixelFormat32bppPBGRA;
                    if t.CopyPixels(
                        prc,
                        w,
                        h,
                        &fmt,
                        windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                        stride,
                        &mut buf,
                    )
                    .is_ok()
                    {
                        crate::log::line(&format!(
                            "decode src={}x{} orient={} dct={}x{} max={} crop={}",
                            sw,
                            sh,
                            orientation,
                            w,
                            h,
                            max_side,
                            src_crop
                                .map(|c| format!("{},{} {}x{}", c.x, c.y, c.w, c.h))
                                .unwrap_or_default()
                        ));
                        crate::log::line(&format!(
                            "timing open={:?} dct total={:?}",
                            t_open,
                            t_all.elapsed()
                        ));
                        return Ok(frame_from_pixels(
                            gen,
                            refine,
                            buf,
                            w,
                            h,
                            &frame_src,
                        ));
                    }
                }
            }
        }

        // CMYK JPEG：让解码器直接出目标尺寸；有 crop 时同时传 prc。
        if is_cmyk {
            if let Ok(t) =
                frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>()
            {
                let (mut w, mut h) = (tw, th);
                let mut fmt = GUID_WICPixelFormat32bppCMYK;
                let mut ok = true;
                if src_crop.is_none() {
                    ok = t.GetClosestSize(&mut w, &mut h).is_ok() && w > 0 && h > 0;
                    if ok && w > tw + tw / 2 {
                        let (mut w2, mut h2) = (tw * 3 / 4, th * 3 / 4);
                        if t.GetClosestSize(&mut w2, &mut h2).is_ok() && w2 > 0 && w2 < w {
                            w = w2;
                            h = h2;
                        }
                    }
                }
                if ok
                    && t.GetClosestPixelFormat(&mut fmt).is_ok()
                    && fmt == GUID_WICPixelFormat32bppCMYK
                {
                    let wic_rect = src_crop.map(|c| WICRect {
                        X: c.x as i32,
                        Y: c.y as i32,
                        Width: c.w as i32,
                        Height: c.h as i32,
                    });
                    let prc = wic_rect
                        .as_ref()
                        .map(|r| r as *const WICRect)
                        .unwrap_or(std::ptr::null());
                    let stride = w * 4;
                    let mut raw = crate::bufpool::acquire((stride * h) as usize);
                    if t.CopyPixels(
                        prc,
                        w,
                        h,
                        &fmt,
                        windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                        stride,
                        &mut raw,
                    )
                    .is_ok()
                    {
                        crate::log::line(&format!(
                            "decode CMYK dct src={}x{} orient={} -> {}x{} crop={}",
                            sw,
                            sh,
                            orientation,
                            w,
                            h,
                            src_crop
                                .map(|c| format!("{},{} {}x{}", c.x, c.y, c.w, c.h))
                                .unwrap_or_default()
                        ));
                        match cmyk_to_bgra(icc.as_deref(), &raw, w, h) {
                            Ok(out) => {
                                crate::log::line(&format!(
                                    "timing open={:?} dct total={:?}",
                                    t_open,
                                    t_all.elapsed()
                                ));
                                return Ok(frame_from_pixels(
                                    gen,
                                    refine,
                                    out,
                                    w,
                                    h,
                                    &frame_src,
                                ));
                            }
                            Err(e) => crate::log::line(&format!("cmyk dct icc failed: {e}")),
                        }
                    }
                }
            }
        }

        let t_scale = t_all.elapsed();
        crate::log::line(&format!(
            "decode src={}x{} orient={} scale={:.4} out={}x{} max={} crop={}",
            sw,
            sh,
            orientation,
            scale,
            tw,
            th,
            max_side,
            src_crop
                .map(|c| format!("{},{} {}x{}", c.x, c.y, c.w, c.h))
                .unwrap_or_default()
        ));

        // CMYK crop 必须先把裁剪区按 CMYK 读出来交给 lcms2；不能让 WIC
        // 的 scaler 直接输出 PBGRA，否则 100% 会和 fit 路径产生细微色差。
        if is_cmyk {
            if let Some(c) = src_crop {
                if let Ok(clipper) = factory.CreateBitmapClipper() {
                    let rect = WICRect {
                        X: c.x as i32,
                        Y: c.y as i32,
                        Width: c.w as i32,
                        Height: c.h as i32,
                    };
                    if clipper.Initialize(&frame, &rect).is_ok() {
                        if let Ok(source) = clipper.cast::<IWICBitmapSource>() {
                            if source
                                .GetPixelFormat()
                                .map(|pf| pf == GUID_WICPixelFormat32bppCMYK)
                                .unwrap_or(false)
                            {
                                let stride = c.w * 4;
                                let mut raw = crate::bufpool::acquire((stride * c.h) as usize);
                                if source
                                    .CopyPixels(std::ptr::null(), stride, &mut raw)
                                    .is_ok()
                                {
                                    if let Ok(out) = cmyk_to_bgra(icc.as_deref(), &raw, c.w, c.h)
                                    {
                                        match scale_bgra(factory, &out, c.w, c.h, tw, th) {
                                            Ok((out, ow, oh)) => {
                                                crate::log::line(&format!(
                                                    "cmyk crop lcms {}x{} -> {}x{} at {},{}",
                                                    c.w, c.h, ow, oh, c.x, c.y
                                                ));
                                                return Ok(frame_from_pixels(
                                                    gen,
                                                    refine,
                                                    out,
                                                    ow,
                                                    oh,
                                                    &frame_src,
                                                ));
                                            }
                                            Err(e) => {
                                                crate::log::line(&format!("cmyk crop scale failed: {e}"))
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 有裁剪先裁源矩形，再按目标尺寸缩放；尺寸没变就不多拷一次。
        let source: IWICBitmapSource = if let Some(c) = src_crop {
            let clipper = factory.CreateBitmapClipper().map_err(|e| e.to_string())?;
            let rect = WICRect {
                X: c.x as i32,
                Y: c.y as i32,
                Width: c.w as i32,
                Height: c.h as i32,
            };
            clipper
                .Initialize(&frame, &rect)
                .map_err(|e| format!("{}: {e}", t("裁剪失败", "Crop failed")))?;
            if tw == c.w && th == c.h {
                clipper
                    .cast::<IWICBitmapSource>()
                    .map_err(|e| e.to_string())?
            } else {
                let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
                scaler
                    .Initialize(&clipper, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                    .map_err(|e| format!("{}: {e}", t("缩放失败", "Scale failed")))?;
                scaler
                    .cast::<IWICBitmapSource>()
                    .map_err(|e| e.to_string())?
            }
        } else if tw == sw && th == sh {
            frame
                .cast::<IWICBitmapSource>()
                .map_err(|e| e.to_string())?
        } else {
            let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
            scaler
                .Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                .map_err(|e| format!("{}: {e}", t("缩放失败", "Scale failed")))?;
            scaler
                .cast::<IWICBitmapSource>()
                .map_err(|e| e.to_string())?
        };

        let stride = tw * 4;
        let mut buf = crate::bufpool::acquire((stride * th) as usize);

        if is_cmyk {
            // WIC 的 scaler 对 CMYK 的输出格式不一定是 CMYK：
            // 有的 TIFF 会直接给 PBGRA（已经做过色彩转换），再按 CMYK 解释
            // 就会把 A=255 当成 K=255，整张图发黑。这里按实际格式分流。
            let pf = source
                .GetPixelFormat()
                .unwrap_or(GUID_WICPixelFormat32bppPBGRA);
            if pf == GUID_WICPixelFormat32bppCMYK {
                if source
                    .CopyPixels(std::ptr::null(), stride, &mut buf)
                    .is_err()
                {
                    return Err(t("读取 CMYK 像素失败", "CMYK pixel read failed").into());
                }
                match cmyk_to_bgra(icc.as_deref(), &buf, tw, th) {
                    Ok(v) => buf = v,
                    Err(e) => {
                        crate::log::line(&format!("cmyk transform failed: {e}"));
                        let converter =
                            factory.CreateFormatConverter().map_err(|e| e.to_string())?;
                        converter
                            .Initialize(
                                &source,
                                &GUID_WICPixelFormat32bppPBGRA,
                                WICBitmapDitherTypeNone,
                                None,
                                0.0,
                                Default::default(),
                            )
                            .map_err(|e| {
                                format!(
                                    "{}: {e}",
                                    t("像素格式转换失败", "Pixel format conversion failed")
                                )
                            })?;
                        converter
                            .CopyPixels(std::ptr::null(), stride, &mut buf)
                            .map_err(|e| {
                                format!("{}: {e}", t("读取像素失败", "Pixel read failed"))
                            })?;
                    }
                }
            } else if pf == GUID_WICPixelFormat32bppPBGRA
                || pf == windows::Win32::Graphics::Imaging::GUID_WICPixelFormat32bppBGRA
            {
                source
                    .CopyPixels(std::ptr::null(), stride, &mut buf)
                    .map_err(|e| format!("{}: {e}", t("读取像素失败", "Pixel read failed")))?;
                // CMYK 没有透明通道；有的转换器会把 alpha 留成 0。
                for px in buf.as_chunks_mut::<4>().0 {
                    px[3] = 255;
                }
                crate::log::line(&format!("cmyk scaler output {:?} used directly", pf));
            } else {
                let converter = factory.CreateFormatConverter().map_err(|e| e.to_string())?;
                converter
                    .Initialize(
                        &source,
                        &GUID_WICPixelFormat32bppPBGRA,
                        WICBitmapDitherTypeNone,
                        None,
                        0.0,
                        Default::default(),
                    )
                    .map_err(|e| {
                        format!(
                            "{}: {e}",
                            t("像素格式转换失败", "Pixel format conversion failed")
                        )
                    })?;
                converter
                    .CopyPixels(std::ptr::null(), stride, &mut buf)
                    .map_err(|e| format!("{}: {e}", t("读取像素失败", "Pixel read failed")))?;
            }
        } else {
            let converter = factory.CreateFormatConverter().map_err(|e| e.to_string())?;
            converter
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    Default::default(),
                )
                .map_err(|e| {
                    format!(
                        "{}: {e}",
                        t("像素格式转换失败", "Pixel format conversion failed")
                    )
                })?;
            converter
                .CopyPixels(std::ptr::null(), stride, &mut buf)
                .map_err(|e| format!("{}: {e}", t("读取像素失败", "Pixel read failed")))?;
        }
        let t_copy = t_all.elapsed();

        let frame = frame_from_pixels(gen, refine, buf, tw, th, &frame_src);
        crate::log::line(&format!(
            "timing open={:?} scale_setup={:?} copy={:?} orient={:?} total={:?}",
            t_open,
            t_scale - t_open,
            t_copy - t_scale,
            t_all.elapsed() - t_copy,
            t_all.elapsed()
        ));
        Ok(frame)
    }
}

/// 打印专用解码：按目标像素尺寸解一帧，不用屏幕 base 放大。
pub fn decode_for_print(
    path: &std::path::Path,
    page: u32,
    max_side: u32,
) -> std::result::Result<Frame, String> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("{}: {e}", t("WIC 初始化失败", "WIC init failed")))?;
        let mut session = None;
        let latest = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let activity = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (job_tx, _job_rx) = channel();
        decode_one(
            &factory,
            &mut session,
            &latest,
            &activity,
            &job_tx,
            &CachePolicy::disabled(),
            DecodeRequest {
                path,
                gen: 0,
                max_side,
                refine: true,
                page,
                crop: None,
            },
        )
    }
}

fn webp_anim_info(path: &std::path::Path) -> Option<(Vec<u32>, u16)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let file_len = f.metadata().ok()?.len();
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return None;
    }
    let mut pos = 12u64;
    let mut delays = Vec::new();
    let mut loops = 0u16;
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() {
            break;
        }
        let len = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        let body = pos + 8;
        if body + len > file_len {
            break;
        }
        match &ch[0..4] {
            b"ANIM" if len >= 6 => {
                let mut b = [0u8; 6];
                f.read_exact(&mut b).ok()?;
                loops = u16::from_le_bytes([b[4], b[5]]);
            }
            b"ANMF" if len >= 16 => {
                let mut b = [0u8; 15];
                f.read_exact(&mut b).ok()?;
                let d = &b[12..15];
                let ms = d[0] as u32 | ((d[1] as u32) << 8) | ((d[2] as u32) << 16);
                delays.push(ms.max(20));
            }
            _ => {}
        }
        pos = body + len + (len & 1);
    }
    if delays.is_empty() {
        None
    } else {
        Some((delays, loops))
    }
}

fn decode_webp_anim(
    factory: &IWICImagingFactory,
    decoder: &IWICBitmapDecoder,
    page_count: u32,
    max_side: u32,
    path: &std::path::Path,
    _rotate: crate::rotate::Support,
) -> Option<crate::gif::Anim> {
    if page_count == 0 || page_count > 240 {
        return None;
    }
    unsafe {
    let frame0 = decoder.GetFrame(0).ok()?;
    let mut sw = 0u32;
    let mut sh = 0u32;
    frame0.GetSize(&mut sw, &mut sh).ok()?;
    if sw == 0 || sh == 0 {
        return None;
    }
    let scale = (max_side.max(64) as f64 / sw.max(sh) as f64).min(1.0);
    let tw = ((sw as f64 * scale).round() as u32).max(1);
    let th = ((sh as f64 * scale).round() as u32).max(1);
    if tw as u64 * th as u64 * page_count as u64 > 100_000_000 {
        return None;
    }
    let (delays, loops) = webp_anim_info(path)?;
    if delays.len() != page_count as usize {
        return None;
    }
    let mut frames = Vec::with_capacity(page_count as usize);
    let mut has_alpha = false;
    for i in 0..page_count {
        let frame = if i == 0 {
            frame0.clone()
        } else {
            decoder.GetFrame(i).ok()?
        };
        let source: IWICBitmapSource = frame.cast().ok()?;
        let source: IWICBitmapSource = if tw == sw && th == sh {
            source
        } else {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&source, tw, th, WICBitmapInterpolationModeHighQualityCubic)
                .ok()?;
            scaler.cast().ok()?
        };
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                Default::default(),
            )
            .ok()?;
        let stride = tw * 4;
        let mut buf = crate::bufpool::acquire((stride * th) as usize);
        converter
            .CopyPixels(std::ptr::null(), stride, &mut buf)
            .ok()?;
        has_alpha |= crate::simd::has_non_opaque_px(&buf);
        frames.push(buf);
    }
    Some(crate::gif::Anim {
        frames,
        delays,
        loops,
        width: tw,
        height: th,
        disp_w: sw,
        disp_h: sh,
        has_alpha,
    })
    }
}

struct WebpStream {
    opened: Opened,
    factory: IWICImagingFactory,
    pages: u32,
    next: u32,
    sw: u32,
    sh: u32,
    tw: u32,
    th: u32,
    delays: Vec<u32>,
    loops: u16,
}

impl WebpStream {
    fn new(
        factory: IWICImagingFactory,
        opened: Opened,
        pages: u32,
        max_side: u32,
        delays: Vec<u32>,
        loops: u16,
    ) -> Option<Self> {
        if pages == 0 || pages > 4096 || delays.len() != pages as usize {
            return None;
        }
        unsafe {
            let frame0 = opened.decoder.GetFrame(0).ok()?;
            let mut sw = 0u32;
            let mut sh = 0u32;
            frame0.GetSize(&mut sw, &mut sh).ok()?;
            if sw == 0 || sh == 0 {
                return None;
            }
            let scale = (max_side.max(64) as f64 / sw.max(sh) as f64).min(1.0);
            let tw = ((sw as f64 * scale).round() as u32).max(1);
            let th = ((sh as f64 * scale).round() as u32).max(1);
            Some(Self {
                opened,
                factory,
                pages,
                next: 0,
                sw,
                sh,
                tw,
                th,
                delays,
                loops,
            })
        }
    }

    fn meta(&self) -> crate::gif::AnimMeta {
        crate::gif::AnimMeta {
            delays: self.delays.clone(),
            loops: self.loops,
            width: self.tw,
            height: self.th,
            disp_w: self.sw,
            disp_h: self.sh,
            has_alpha: false,
            total: self.pages,
        }
    }

    fn next_frame(&mut self) -> Result<Option<crate::gif::AnimFrame>, String> {
        if self.next >= self.pages {
            return Ok(None);
        }
        let i = self.next;
        unsafe {
            let frame = self
                .opened
                .decoder
                .GetFrame(i)
                .map_err(|e| format!("webp frame: {e}"))?;
            let source: IWICBitmapSource = frame.cast().map_err(|e| e.to_string())?;
            let source: IWICBitmapSource = if self.tw == self.sw && self.th == self.sh {
                source
            } else {
                let scaler = self.factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
                scaler
                    .Initialize(
                        &source,
                        self.tw,
                        self.th,
                        WICBitmapInterpolationModeHighQualityCubic,
                    )
                    .map_err(|e| e.to_string())?;
                scaler.cast().map_err(|e| e.to_string())?
            };
            let converter = self
                .factory
                .CreateFormatConverter()
                .map_err(|e| e.to_string())?;
            converter
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let stride = self.tw * 4;
            let mut buf = crate::bufpool::acquire((stride * self.th) as usize);
            converter
                .CopyPixels(std::ptr::null(), stride, &mut buf)
                .map_err(|e| e.to_string())?;
            let has_alpha = crate::simd::has_non_opaque_px(&buf);
            let delay = self.delays[i as usize];
            self.next += 1;
            Ok(Some(crate::gif::AnimFrame {
                pixels: buf,
                width: self.tw,
                height: self.th,
                delay,
                has_alpha,
            }))
        }
    }

    fn reset(&mut self) -> Result<(), String> {
        self.next = 0;
        Ok(())
    }
}

enum AnimSource {
    Gif(crate::gif::GifDecoder),
    Apng(crate::apng::ApngDecoder),
    Webp(WebpStream),
}

impl AnimSource {
    fn next_frame(&mut self) -> Result<Option<crate::gif::AnimFrame>, String> {
        match self {
            AnimSource::Gif(d) => d.next_frame(),
            AnimSource::Apng(d) => d.next_frame(),
            AnimSource::Webp(d) => d.next_frame(),
        }
    }
    fn reset(&mut self) -> Result<(), String> {
        match self {
            AnimSource::Gif(d) => d.reset(),
            AnimSource::Apng(d) => d.reset(),
            AnimSource::Webp(d) => d.reset(),
        }
    }
}

fn start_anim_stream(
    factory: &IWICImagingFactory,
    path: &std::path::Path,
    max_side: u32,
    gen: u64,
) -> Option<(Frame, AnimSource)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let (meta, mut source, first, rotate) = if ext == "gif" {
        let mut d = crate::gif::GifDecoder::open(path, max_side).ok()?;
        let meta = d.meta();
        let first = d.next_frame().ok()??;
        (
            meta,
            AnimSource::Gif(d),
            first,
            crate::rotate::Support::UnsupportedFormat,
        )
    } else if matches!(ext.as_str(), "png" | "apng") && crate::apng::is_apng(path) {
        let mut d = crate::apng::ApngDecoder::open(path, max_side).ok()?;
        let meta = d.meta();
        let first = d.next_frame().ok()??;
        (
            meta,
            AnimSource::Apng(d),
            first,
            crate::rotate::Support::UnsupportedFormat,
        )
    } else if ext == "webp" {
        let opened = open_decoder(factory, path).ok()?;
        let pages = unsafe { opened.decoder.GetFrameCount().ok()? };
        if pages <= 1 {
            return None;
        }
        let (delays, loops) = webp_anim_info(path)?;
        let mut d = WebpStream::new(factory.clone(), opened, pages, max_side, delays, loops)?;
        let mut meta = d.meta();
        let first = d.next_frame().ok()??;
        meta.has_alpha = first.has_alpha;
        (meta, AnimSource::Webp(d), first, crate::rotate::probe(path))
    } else {
        return None;
    };
    let has_alpha = meta.has_alpha || first.has_alpha;
    let frame = Frame {
        gen,
        refine: false,
        preview: false,
        width: first.width,
        height: first.height,
        disp_w: meta.disp_w,
        disp_h: meta.disp_h,
        full_side: meta.disp_w.max(meta.disp_h),
        has_alpha,
        anim: None,
        anim_meta: Some(meta),
        page: 0,
        pages: 1,
        rotate,
        crop: None,
        pixels: Arc::new(first.pixels),
    };
    let _ = &mut source;
    Some((frame, source))
}

fn post_frame_ready(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(
            Some(hwnd),
            WM_FRAME_READY,
            Default::default(),
            Default::default(),
        );
    }
}

fn run_anim_stream(
    hwnd: HWND,
    tx: &Sender<Event>,
    latest: &Arc<AtomicU64>,
    flow: &Arc<AnimFlow>,
    gen: u64,
    mut source: AnimSource,
    meta: &crate::gif::AnimMeta,
) {
    use std::sync::atomic::Ordering;
    let total = meta.total as usize;
    if total == 0 {
        return;
    }
    let frame_bytes = meta.width as u64 * meta.height as u64 * 4;
    let ring = total > 512 || frame_bytes.saturating_mul(total as u64) > 256 * 1024 * 1024;
    // 等 UI 收到首帧并写回 ack/gen，建立流控基准。
    loop {
        if latest.load(Ordering::SeqCst) != gen {
            return;
        }
        if flow.gen.load(Ordering::SeqCst) == gen {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut cycle = flow.cycle.load(Ordering::SeqCst);
    let mut next_idx: usize = 1; // 首帧已随 Frame 发送
    loop {
        if latest.load(Ordering::SeqCst) != gen {
            return;
        }
        let fc = flow.cycle.load(Ordering::SeqCst);
        if fc != cycle {
            if source.reset().is_err() {
                return;
            }
            cycle = fc;
            match source.next_frame() {
                Ok(Some(f)) => {
                    let _ = tx.send(Event::AnimFrame {
                        gen,
                        cycle,
                        index: 0,
                        width: f.width,
                        height: f.height,
                        delay: f.delay,
                        has_alpha: f.has_alpha,
                        pixels: f.pixels,
                    });
                    post_frame_ready(hwnd);
                }
                _ => return,
            }
            next_idx = 1;
            continue;
        }
        if next_idx >= total {
            if ring {
                std::thread::sleep(std::time::Duration::from_millis(4));
                continue;
            }
            return;
        }
        let ack = flow.ack.load(Ordering::SeqCst);
        if flow.gen.load(Ordering::SeqCst) == gen && next_idx as u64 > ack + 4 {
            std::thread::sleep(std::time::Duration::from_millis(3));
            continue;
        }
        match source.next_frame() {
            Ok(Some(f)) => {
                let delay = f.delay;
                let idx = next_idx as u32;
                let _ = tx.send(Event::AnimFrame {
                    gen,
                    cycle,
                    index: idx,
                    width: f.width,
                    height: f.height,
                    delay,
                    has_alpha: f.has_alpha,
                    pixels: f.pixels,
                });
                next_idx += 1;
                post_frame_ready(hwnd);
            }
            Ok(None) => return,
            Err(e) => {
                crate::log::line(&format!("anim stream error gen={gen}: {e}"));
                return;
            }
        }
    }
}

/// 为超大/耗时图片启动独立的一次性磁盘 tile 缓存构建器：单线程全图解码一次，
/// 后台切块写盘；在线 tile worker 期间不并发重复全解。完成后发 WM_FRAME_READY。
pub fn spawn_cache_builder(hwnd: HWND, path: PathBuf) {
    let Some(token) = crate::tilecache::begin_build(&path) else {
        return;
    };
    let token_thread = token.clone();
    let hwnd_raw = hwnd.0 as isize;
    let path_thread = path.clone();
    let res = std::thread::Builder::new()
        .name("tile-cache-full".into())
        .spawn(move || {
            crate::threading::background_current(true, true);
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let ok = build_tile_cache_blocking(&path_thread, &token_thread);
            let canceled = token_thread.load(Ordering::SeqCst) != 0;
            crate::tilecache::finish_build(&path_thread, ok, canceled);
            if ok {
                crate::tilecache::cleanup();
            }
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            post_frame_ready(hwnd);
        });
    if res.is_err() {
        crate::tilecache::finish_build(&path, false, false);
    }
}

fn build_tile_cache_blocking(path: &std::path::Path, token: &Arc<AtomicU64>) -> bool {
    use std::sync::atomic::Ordering;
    let orientation = crate::files::exif_orientation(path);
    if crate::tilecache::lookup(path, orientation).is_some() {
        return true;
    }
    let factory: IWICImagingFactory =
        match unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) } {
            Ok(f) => f,
            Err(_) => return false,
        };
    let Ok(opened) = open_decoder(&factory, path) else {
        return false;
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let is_jpeg = matches!(ext.as_str(), "jpg" | "jpeg" | "jpe" | "jfif");
    let is_tiff = matches!(ext.as_str(), "tif" | "tiff");
    let is_png = ext == "png";
    unsafe {
        let frame = match opened.decoder.GetFrame(0) {
            Ok(f) => f,
            Err(_) => return false,
        };
        let mut sw = 0u32;
        let mut sh = 0u32;
        if frame.GetSize(&mut sw, &mut sh).is_err() || sw == 0 || sh == 0 {
            return false;
        }
        let is_cmyk = frame
            .GetPixelFormat()
            .map(|g| g == GUID_WICPixelFormat32bppCMYK)
            .unwrap_or(false);
        let full_bytes = sw as u64 * sh as u64 * 4;
        // 超大图全解一次性占用可能 1GB+；可用物理内存不足则放弃，避免整机换页。
        let free = available_physical();
        if free != u64::MAX && free < full_bytes.saturating_add(1_000_000_000) {
            crate::log::line(&format!(
                "tile cache build skipped: low memory need={}MB free={}MB",
                full_bytes / 1048576,
                free / 1048576
            ));
            return false;
        }
        let icc = if is_cmyk {
            if is_jpeg {
                extract_icc(path)
            } else {
                crate::raw::tiff_icc(path)
            }
        } else {
            None
        };
        let fmt = if is_cmyk {
            GUID_WICPixelFormat32bppCMYK
        } else {
            GUID_WICPixelFormat32bppPBGRA
        };
        let stride = sw * 4;
        let mut full = vec![0u8; (stride as usize) * (sh as usize)];
        let mut full_ok = false;
        // CMYK 帧原生就是 32bppCMYK：全尺寸直接 CopyPixels，避免 transform 额外中间缓冲。
        if is_cmyk {
            if let Ok(src) = frame.cast::<IWICBitmapSource>() {
                full_ok = src.CopyPixels(std::ptr::null(), stride, &mut full).is_ok();
            }
        }
        if !full_ok {
            if let Ok(t) =
                frame.cast::<windows::Win32::Graphics::Imaging::IWICBitmapSourceTransform>()
            {
                full_ok = t
                    .CopyPixels(
                        std::ptr::null(),
                        sw,
                        sh,
                        &fmt,
                        windows::Win32::Graphics::Imaging::WICBitmapTransformRotate0,
                        stride,
                        &mut full,
                    )
                    .is_ok();
            }
        }
        if !full_ok && !is_cmyk {
            if let Ok(src) = frame.cast::<IWICBitmapSource>() {
                full_ok = src.CopyPixels(std::ptr::null(), stride, &mut full).is_ok();
            }
        }
        if !full_ok {
            crate::log::line("tile cache builder full decode failed");
            return false;
        }
        if token.load(Ordering::SeqCst) != 0 {
            crate::log::line("tile cache builder canceled after full decode");
            return false;
        }
        let alpha = !is_cmyk && ((is_tiff || is_png) && has_alpha_px(&full));
        let full = Arc::new(full);
        // 两个切块线程各用一个 lcms 转换器（池化复用），大 CMYK 转换可并行。
        let cmyk_pool: Option<std::sync::Mutex<Vec<CmykConverter>>> = if is_cmyk {
            Some(std::sync::Mutex::new(Vec::new()))
        } else {
            None
        };
        let icc_ref = icc.as_deref();
        let t0 = std::time::Instant::now();
        crate::log::line(&format!(
            "tile cache builder start {}x{} cmyk={} full={}MB",
            sw,
            sh,
            is_cmyk,
            full_bytes / 1048576
        ));
        let ok = crate::tilecache::build(
            &factory,
            &crate::tilecache::BuildSpec {
                path,
                orientation,
                w: sw,
                h: sh,
                gen: 0,
                alpha,
                base: None,
                hot: None,
            },
            token,
            |x, y, cw, ch| {
                let region = crop_region(&full, sw, x, y, cw, ch);
                if let Some(pool) = cmyk_pool.as_ref() {
                    let conv = {
                        let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
                        g.pop()
                    };
                    let conv = match conv {
                        Some(c) => c,
                        None => match CmykConverter::new(icc_ref) {
                            Ok(c) => c,
                            Err(_) => return None,
                        },
                    };
                    let out = conv.convert(&region);
                    pool.lock().unwrap_or_else(|e| e.into_inner()).push(conv);
                    Some(out)
                } else {
                    Some(region)
                }
            },
        );
        crate::log::line(&format!(
            "tile cache builder done ok={} in {:?}",
            ok,
            t0.elapsed()
        ));
        if let Ok(v) = Arc::try_unwrap(full) {
            crate::bufpool::release(v);
        }
        ok
    }
}

fn crop_region(src: &[u8], sw: u32, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    for row in 0..h {
        let so = (((y + row) * sw + x) * 4) as usize;
        let do_ = (row * w * 4) as usize;
        out[do_..do_ + (w * 4) as usize].copy_from_slice(&src[so..so + (w * 4) as usize]);
    }
    out
}

fn scale_bgra(
    factory: &IWICImagingFactory,
    buf: &[u8],
    w: u32,
    h: u32,
    tw: u32,
    th: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    if w == tw && h == th {
        return Ok((buf.to_vec(), w, h));
    }
    unsafe {
        let bitmap = factory
            .CreateBitmapFromMemory(
                w,
                h,
                &GUID_WICPixelFormat32bppPBGRA,
                w * 4,
                buf,
            )
            .map_err(|e| e.to_string())?;
        let scaler = factory.CreateBitmapScaler().map_err(|e| e.to_string())?;
        scaler
            .Initialize(
                &bitmap,
                tw,
                th,
                WICBitmapInterpolationModeHighQualityCubic,
            )
            .map_err(|e| e.to_string())?;
        let mut out = crate::bufpool::acquire((tw * th * 4) as usize);
        scaler
            .CopyPixels(std::ptr::null(), tw * 4, &mut out)
            .map_err(|e| e.to_string())?;
        Ok((out, tw, th))
    }
}

/// 复用的 CMYK -> sRGB 转换器；缓存构建时所有 tile 共用一套 profile/transform。
struct CmykConverter {
    tr: lcms2::Transform<u8, u8>,
    _src: lcms2::Profile,
    _dst: lcms2::Profile,
}

impl CmykConverter {
    fn new(embedded: Option<&[u8]>) -> Result<Self, String> {
        let profile_bytes = match embedded {
            Some(b) => b.to_vec(),
            None => {
                let path = system_cmyk_profile().ok_or("找不到 CMYK profile")?;
                std::fs::read(&path).map_err(|e| format!("读取 profile 失败: {e}"))?
            }
        };
        let src = lcms2::Profile::new_icc(&profile_bytes)
            .map_err(|e| format!("profile 无效: {e}"))?;
        let dst = lcms2::Profile::new_srgb();
        let tr = lcms2::Transform::new(
            &src,
            lcms2::PixelFormat::CMYK_8,
            &dst,
            lcms2::PixelFormat::BGRA_8,
            lcms2::Intent::Perceptual,
        )
        .map_err(|e| format!("建立色彩转换失败: {e}"))?;
        Ok(Self { tr, _src: src, _dst: dst })
    }

    fn convert_into(&self, raw: &[u8], out: &mut [u8]) {
        self.tr.transform_pixels(raw, out);
        for px in out.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    fn convert(&self, raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; raw.len()];
        self.convert_into(raw, &mut out);
        out
    }
}

/// CMYK -> sRGB。用 lcms2，和 ImageMagick 同一个引擎。
fn icc_hash(embedded: Option<&[u8]>) -> u64 {
    let Some(b) = embedded else { return 0 };
    let mut h = 0xcbf29ce484222325u64;
    for x in b.iter().take(4096) {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= b.len() as u64;
    h
}

thread_local! {
    static CMYK_CACHE: std::cell::RefCell<Option<(u64, CmykConverter)>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn cmyk_to_bgra(
    embedded: Option<&[u8]>,
    raw: &[u8],
    w: u32,
    h: u32,
) -> Result<Vec<u8>, String> {
    let t0 = std::time::Instant::now();
    // 大 CMYK 图按行分条并行转换；每个线程独立 lcms 转换器，互不共享状态。
    let pixels = raw.len() / 4;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(4);
    if cores >= 2 && pixels >= 1_500_000 && w > 0 && h >= 64 {
        let threads = cores.min((h as usize) / 32).max(2);
        let row_bytes = w as usize * 4;
        let total_rows = raw.len() / row_bytes.max(1);
        if total_rows >= threads {
            let rows_per = total_rows.div_ceil(threads);
            let mut out = crate::bufpool::acquire(raw.len());
            let fail: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
            std::thread::scope(|scope| {
                for (rc, oc) in raw
                    .chunks(rows_per * row_bytes)
                    .zip(out.chunks_mut(rows_per * row_bytes))
                {
                    let fail = &fail;
                    scope.spawn(move || {
                        match CmykConverter::new(embedded) {
                            Ok(conv) => conv.convert_into(rc, oc),
                            Err(e) => {
                                let mut g = fail.lock().unwrap_or_else(|x| x.into_inner());
                                if g.is_none() {
                                    *g = Some(e);
                                }
                            }
                        }
                    });
                }
            });
            if let Some(e) = fail.into_inner().unwrap_or_else(|x| x.into_inner()) {
                return Err(e);
            }
            if std::env::var_os("MICASA_LCMS_LOG").is_some() {
                crate::log::line(&format!(
                    "lcms parallel {} threads profile+transform={:?}",
                    threads,
                    t0.elapsed()
                ));
            }
            return Ok(out);
        }
    }
    let key = icc_hash(embedded);
    let out = CMYK_CACHE.with(|cell| -> Result<Vec<u8>, String> {
        let need_new = cell.borrow().as_ref().map(|(k, _)| *k != key).unwrap_or(true);
        if need_new {
            let conv = CmykConverter::new(embedded)?;
            *cell.borrow_mut() = Some((key, conv));
        }
        let borrow = cell.borrow();
        let (_, conv) = borrow.as_ref().expect("cmyk converter");
        Ok(conv.convert(raw))
    })?;
    if std::env::var_os("MICASA_LCMS_LOG").is_some() {
        crate::log::line(&format!("lcms profile+transform={:?}", t0.elapsed()));
    }
    Ok(out)
}

fn system_cmyk_profile() -> Option<std::path::PathBuf> {
    static CACHE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    CACHE.get_or_init(system_cmyk_profile_uncached).clone()
}

fn system_cmyk_profile_uncached() -> Option<std::path::PathBuf> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let dir = std::path::Path::new(&root)
        .join("System32")
        .join("spool")
        .join("drivers")
        .join("color");
    let mut best: Option<std::path::PathBuf> = None;
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let p = entry.path();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "icm" && ext != "icc" {
            continue;
        }
        let mut head = [0u8; 40];
        if std::fs::File::open(&p)
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
            .is_err()
        {
            continue;
        }
        if &head[16..20] != b"CMYK" {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.contains("swop") || name.contains("fogra") || name.contains("coated") {
            return Some(p);
        }
        best = Some(p);
    }
    best
}

/// 有些编码器（例如微信导出）把 JPEG 组件 ID 写成 0/1/2，
/// WIC 会因此跳过 YCbCr 转换，画面变暗发绿。这里把 ID 改回 1/2/3。
/// 把源像素按 EXIF 方向转成显示方向。像素格式是 4 字节 BGRA。
pub(crate) fn apply_orientation(
    src: Vec<u8>,
    w: u32,
    h: u32,
    orientation: u16,
) -> (Vec<u8>, u32, u32) {
    if orientation <= 1 || orientation > 8 {
        return (src, w, h);
    }

    let (dw, dh) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut dst = crate::bufpool::acquire(src.len());
    let (sw, sh) = (w as usize, h as usize);
    let dwu = dw as usize;

    for y in 0..sh {
        for x in 0..sw {
            let (dx, dy) = match orientation {
                2 => (sw - 1 - x, y),
                3 => (sw - 1 - x, sh - 1 - y),
                4 => (x, sh - 1 - y),
                5 => (y, x),
                6 => (sh - 1 - y, x),
                7 => (sh - 1 - y, sw - 1 - x),
                8 => (y, sw - 1 - x),
                _ => (x, y),
            };
            let si = (y * sw + x) * 4;
            let di = (dy * dwu + dx) * 4;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }

    (dst, dw, dh)
}
