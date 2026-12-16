//! 大图 tile 缓存。
//!
//! 只缓存 progressive JPEG 首次全解后的全分辨率块；每块是独立 JPEG，
//! 后续 100% 局部浏览只读附近几块。缓存是可丢弃数据，不需要数据库：
//! 一个 meta.txt + 一组块文件，坏了就删掉重建。

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapDecoder, IWICBitmapFrameEncode, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

use crate::decode::CropRect;

const VERSION: u32 = 2;
const TILE: u32 = 1024;
const MAX_AGE_SECS: u64 = 7 * 24 * 60 * 60;
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// 主解码器和放大镜可能同时首次触发同一张图；全局串行化 build，
/// 第二个线程进入时直接命中已完成的 meta，不重复覆盖。
static BUILD_LOCK: Mutex<()> = Mutex::new(());

/// 已解码 tile 的内存 LRU。crop 通常只碰 1–4 块，重复平移/放大镜
/// 可以直接复用，省掉 WIC 打开文件和解码的耗时。
const TILE_MEM_BUDGET: usize = 64 * 1024 * 1024;

type TileKey = (PathBuf, u32, u32);

struct TileMem {
    map: HashMap<TileKey, Arc<Vec<u8>>>,
    order: VecDeque<TileKey>,
    bytes: usize,
}

static TILE_MEM: std::sync::LazyLock<Mutex<TileMem>> = std::sync::LazyLock::new(|| {
    Mutex::new(TileMem {
        map: HashMap::new(),
        order: VecDeque::new(),
        bytes: 0,
    })
});

fn tile_mem_get(file: &Path, tw: u32, th: u32) -> Option<Arc<Vec<u8>>> {
    let key = (file.to_path_buf(), tw, th);
    let mut mem = TILE_MEM.lock().unwrap_or_else(|e| e.into_inner());
    let buf = mem.map.get(&key)?.clone();
    if let Some(pos) = mem.order.iter().position(|k| k == &key) {
        mem.order.remove(pos);
    }
    mem.order.push_back(key);
    Some(buf)
}

fn tile_mem_put(file: &Path, tw: u32, th: u32, buf: Arc<Vec<u8>>) {
    let len = buf.len();
    if len > TILE_MEM_BUDGET {
        return;
    }
    let key = (file.to_path_buf(), tw, th);
    let mut mem = TILE_MEM.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = mem.map.remove(&key) {
        mem.bytes = mem.bytes.saturating_sub(old.len());
        if let Some(pos) = mem.order.iter().position(|k| k == &key) {
            mem.order.remove(pos);
        }
    }
    mem.bytes += len;
    mem.map.insert(key.clone(), buf);
    mem.order.push_back(key);
    while mem.bytes > TILE_MEM_BUDGET {
        let Some(old) = mem.order.pop_front() else { break };
        if let Some(buf) = mem.map.remove(&old) {
            mem.bytes = mem.bytes.saturating_sub(buf.len());
        }
    }
}

/// 清理不必每次 build 都全量扫盘；10 分钟内只跑一次。
const CLEANUP_INTERVAL_SECS: u64 = 10 * 60;
static LAST_CLEANUP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub struct Entry {
    dir: PathBuf,
    pub w: u32,
    pub h: u32,
    pub disp_w: u32,
    pub disp_h: u32,
    pub tile: u32,
    pub alpha: bool,
    pub base: Option<(u32, u32)>,
}

fn base_dir() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("MICASA_CACHE_DIR") {
        return Some(PathBuf::from(custom));
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    if exe_dir.join("micasa.ini").exists() {
        return Some(exe_dir.join("micasa-cache"));
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    Some(base.join("micasa"))
}

fn root() -> Option<PathBuf> {
    let dir = base_dir()?.join("tiles-v1");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn hash_key(path: &Path, size: u64, mtime: u64, orientation: u16) -> String {
    let mut h = 1469598103934665603u64;
    for u in path.as_os_str().to_string_lossy().encode_utf16() {
        h ^= u as u64;
        h = h.wrapping_mul(1099511628211);
    }
    for v in [size, mtime, orientation as u64, VERSION as u64, TILE as u64] {
        h ^= v;
        h = h.wrapping_mul(1099511628211);
    }
    format!("{h:016x}")
}

fn meta_now(path: &Path, orientation: u16) -> Option<(u64, u64, String)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some((meta.len(), mtime, hash_key(path, meta.len(), mtime, orientation)))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct Meta {
    w: u32,
    h: u32,
    disp_w: u32,
    disp_h: u32,
    bytes: u64,
    base_w: u32,
    base_h: u32,
    alpha: bool,
}

fn read_meta(dir: &Path) -> Option<Meta> {
    let text = fs::read_to_string(dir.join("meta.txt")).ok()?;
    let mut ver = 0u32;
    let mut m = Meta {
        w: 0,
        h: 0,
        disp_w: 0,
        disp_h: 0,
        bytes: 0,
        base_w: 0,
        base_h: 0,
        alpha: false,
    };
    let mut complete = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "version" => ver = v.trim().parse().unwrap_or(0),
            "w" => m.w = v.trim().parse().unwrap_or(0),
            "h" => m.h = v.trim().parse().unwrap_or(0),
            "disp_w" => m.disp_w = v.trim().parse().unwrap_or(0),
            "disp_h" => m.disp_h = v.trim().parse().unwrap_or(0),
            "bytes" => m.bytes = v.trim().parse().unwrap_or(0),
            "base_w" => m.base_w = v.trim().parse().unwrap_or(0),
            "base_h" => m.base_h = v.trim().parse().unwrap_or(0),
            "alpha" => m.alpha = v.trim() == "1",
            "complete" => complete = v.trim() == "1",
            _ => {}
        }
    }
    if ver != VERSION || m.w == 0 || m.h == 0 || !complete {
        return None;
    }
    Some(m)
}

/// 查找可用的完整缓存。源文件大小/mtime/方向变化都会 miss。
pub fn lookup(path: &Path, orientation: u16) -> Option<Entry> {
    let (_size, _mtime, key) = meta_now(path, orientation)?;
    let dir = root()?.join(key);
    let meta = read_meta(&dir)?;
    if !dir.join("full").is_dir() {
        return None;
    }
    let base_name = if meta.alpha { "base.png" } else { "base.jpg" };
    let base = if meta.base_w > 0 && meta.base_h > 0 && dir.join(base_name).is_file() {
        Some((meta.base_w, meta.base_h))
    } else {
        None
    };
    Some(Entry {
        dir,
        w: meta.w,
        h: meta.h,
        disp_w: if meta.disp_w > 0 { meta.disp_w } else { meta.w },
        disp_h: if meta.disp_h > 0 { meta.disp_h } else { meta.h },
        tile: TILE,
        alpha: meta.alpha,
        base,
    })
}

/// 命中后刷新 last_used；按目录节流写盘，避免平移时高频小文件 I/O。
pub fn touch(entry: &Entry) {
    use std::sync::{LazyLock, Mutex};
    static TOUCHED: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    const TOUCH_THROTTLE_SECS: u64 = 10 * 60;
    let now = now_secs();
    let mut map = TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
    let last = map.get(&entry.dir).copied().unwrap_or(0);
    if now.saturating_sub(last) < TOUCH_THROTTLE_SECS {
        return;
    }
    map.insert(entry.dir.clone(), now);
    if map.len() > 256 {
        map.retain(|_, t| now.saturating_sub(*t) < TOUCH_THROTTLE_SECS);
    }
    drop(map);
    let _ = fs::write(entry.dir.join("used"), now.to_string());
}

/// 低内存时释放 tile 内存缓存。
pub fn trim_memory() {
    let mut mem = TILE_MEM.lock().unwrap_or_else(|e| e.into_inner());
    mem.map.clear();
    mem.order.clear();
    mem.bytes = 0;
}

fn write_png(
    factory: &IWICImagingFactory,
    path: &Path,
    w: u32,
    h: u32,
    bgra: &[u8],
) -> Result<(), String> {
    // WIC 的 PNG 编码器要直通 alpha；缓存里统一存 PBGRA，先反预乘。
    let mut straight = bgra.to_vec();
    for px in straight.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((px[0] as u32 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255) / a).min(255) as u8;
        }
    }
    unsafe {
        let bitmap = factory
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, &straight)
            .map_err(|e| e.to_string())?;
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let stream = factory.CreateStream().map_err(|e| e.to_string())?;
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| e.to_string())?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| e.to_string())?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| e.to_string())?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| e.to_string())?;
        let frame = frame.ok_or("no png frame")?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame.SetSize(w, h).map_err(|e| e.to_string())?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        frame
            .WriteSource(&bitmap, std::ptr::null())
            .map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        encoder.Commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn write_image(
    factory: &IWICImagingFactory,
    path: &Path,
    alpha: bool,
    w: u32,
    h: u32,
    bgra: &[u8],
) -> Result<(), String> {
    if alpha {
        return write_png(factory, path, w, h, bgra);
    }
    unsafe {
        let bitmap = factory
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, bgra)
            .map_err(|e| e.to_string())?;
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let stream = factory.CreateStream().map_err(|e| e.to_string())?;
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| e.to_string())?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| e.to_string())?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| e.to_string())?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| e.to_string())?;
        let frame = frame.ok_or("no jpeg frame")?;
        frame.Initialize(None).map_err(|e| e.to_string())?;
        frame.SetSize(w, h).map_err(|e| e.to_string())?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(|e| e.to_string())?;
        frame
            .WriteSource(&bitmap, std::ptr::null())
            .map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        encoder.Commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            total += dir_size(&e.path());
        } else if let Ok(m) = e.metadata() {
            total += m.len();
        }
    }
    total
}

/// 建缓存需要的一组图像信息；避免 build 参数列表过长。
pub struct BuildSpec<'a> {
    pub path: &'a Path,
    pub orientation: u16,
    pub w: u32,
    pub h: u32,
    pub gen: u64,
    pub alpha: bool,
    pub base: Option<(&'a [u8], u32, u32)>,
    /// 优先构建的视口热区（源文件坐标）。
    pub hot: Option<CropRect>,
}

/// 从全分辨率像素切 tile 写盘。`tile_pixels(level,x,y,w,h)` 返回 BGRA。
/// 缓存写入是临时目录 + 原子 rename，半途失败不会留下可用标记。
pub fn build<F>(
    factory: &IWICImagingFactory,
    spec: &BuildSpec,
    latest: &std::sync::atomic::AtomicU64,
    tile_pixels: F,
) -> bool
where
    F: Fn(u32, u32, u32, u32) -> Option<Vec<u8>> + Sync,
{
    use std::sync::atomic::Ordering;
    let BuildSpec {
        path,
        orientation,
        w,
        h,
        gen,
        alpha,
        base,
        hot,
    } = *spec;
    // 两个 decoder 可能并发首次建同一张图；锁只保护写入，不阻塞读缓存。
    let _build_guard = BUILD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(root) = root() else { return false };
    let Some((_size, _mtime, key)) = meta_now(path, orientation) else {
        return false;
    };
    let dest = root.join(&key);
    if read_meta(&dest).is_some() {
        return true;
    }
    let tmp = root.join(format!(".tmp-{}-{key}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    if fs::create_dir_all(tmp.join("full")).is_err() {
        return false;
    }
    if let Some((px, bw, bh)) = base {
        let name = if alpha { "base.png" } else { "base.jpg" };
        if write_image(factory, &tmp.join(name), alpha, bw, bh, px).is_err() {
            let _ = fs::remove_dir_all(&tmp);
            return false;
        }
    }
    let nx = w.div_ceil(TILE);
    let ny = h.div_ceil(TILE);
    let tile_count = (nx as usize) * (ny as usize);
    // 优先构建当前视口/邻近热区，其余再补全。
    let mut order: Vec<usize> = (0..tile_count).collect();
    if let Some(hr) = hot {
        let hx = (hr.x as f64 + hr.w as f64 * 0.5) / w.max(1) as f64 * nx as f64;
        let hy = (hr.y as f64 + hr.h as f64 * 0.5) / h.max(1) as f64 * ny as f64;
        order.sort_by_key(|&i| {
            let tx = (i % nx as usize) as f64 + 0.5;
            let ty = (i / nx as usize) as f64 + 0.5;
            (((tx - hx).powi(2) + (ty - hy).powi(2)) * 1000.0) as i64
        });
    }
    // 每个线程独立 WIC factory/encoder；最多 2 路，限制后台并发与内存峰值。
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().min(2))
        .unwrap_or(1)
        .min(tile_count.max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let ok_flag = std::sync::atomic::AtomicBool::new(true);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                crate::threading::background_current(true, true);
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                let factory: IWICImagingFactory = match unsafe {
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                } {
                    Ok(f) => f,
                    Err(_) => {
                        ok_flag.store(false, Ordering::SeqCst);
                        return;
                    }
                };
                loop {
                    if !ok_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    if latest.load(Ordering::SeqCst) != gen {
                        ok_flag.store(false, Ordering::SeqCst);
                        break;
                    }
                    let oi = next.fetch_add(1, Ordering::SeqCst);
                    if oi >= tile_count {
                        break;
                    }
                    let i = order[oi];
                    let tx = (i % nx as usize) as u32;
                    let ty = (i / nx as usize) as u32;
                    let x = tx * TILE;
                    let y = ty * TILE;
                    let tw = (w - x).min(TILE);
                    let th = (h - y).min(TILE);
                    let Some(px) = tile_pixels(x, y, tw, th) else {
                        ok_flag.store(false, Ordering::SeqCst);
                        break;
                    };
                    let ext = if alpha { "png" } else { "jpg" };
                    let file = tmp.join("full").join(format!("{tx}_{ty}.{ext}"));
                    if write_image(&factory, &file, alpha, tw, th, &px).is_err() {
                        ok_flag.store(false, Ordering::SeqCst);
                        break;
                    }
                }
            });
        }
    });
    let ok = ok_flag.load(Ordering::SeqCst);
    if !ok {
        let _ = fs::remove_dir_all(&tmp);
        return false;
    }
    let bytes = dir_size(&tmp);
    let (disp_w, disp_h) = if orientation >= 5 { (h, w) } else { (w, h) };
    let (base_w, base_h) = base.map(|(_, bw, bh)| (bw, bh)).unwrap_or((0, 0));
    let meta = format!(
        "version={VERSION}\nw={w}\nh={h}\ndisp_w={disp_w}\ndisp_h={disp_h}\nbase_w={base_w}\nbase_h={base_h}\nalpha={}\ntile={TILE}\nbytes={bytes}\ncomplete=1\n", if alpha { 1 } else { 0 }
    );
    let meta_ok = fs::File::create(tmp.join("meta.txt"))
        .and_then(|mut f| f.write_all(meta.as_bytes()))
        .is_ok();
    if !meta_ok {
        let _ = fs::remove_dir_all(&tmp);
        return false;
    }
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    if fs::rename(&tmp, &dest).is_err() {
        let _ = fs::remove_dir_all(&tmp);
        return false;
    }
    true
}

unsafe fn load_tile(
    factory: &IWICImagingFactory,
    file: &Path,
    tw: u32,
    th: u32,
) -> Option<Vec<u8>> {
    let wide: Vec<u16> = file
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let decoder: IWICBitmapDecoder = factory
        .CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
        .ok()?;
    let frame = decoder.GetFrame(0).ok()?;
    let mut sw = 0u32;
    let mut sh = 0u32;
    frame.GetSize(&mut sw, &mut sh).ok()?;
    if sw != tw || sh != th {
        return None;
    }
    let converter = factory.CreateFormatConverter().ok()?;
    converter
        .Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            Default::default(),
        )
        .ok()?;
    let stride = tw * 4;
    let mut buf = crate::bufpool::acquire((stride * th) as usize);
    let src: IWICBitmapSource = converter.cast().ok()?;
    src.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
    Some(buf)
}

fn load_tile_cached(
    factory: &IWICImagingFactory,
    file: &Path,
    tw: u32,
    th: u32,
) -> Option<Arc<Vec<u8>>> {
    if let Some(buf) = tile_mem_get(file, tw, th) {
        return Some(buf);
    }
    let buf = Arc::new(unsafe { load_tile(factory, file, tw, th) }?);
    tile_mem_put(file, tw, th, buf.clone());
    Some(buf)
}

/// 读 fit 用的 base 图（已转正），返回 BGRA。
pub fn load_base(
    factory: &IWICImagingFactory,
    entry: &Entry,
) -> Option<(Vec<u8>, u32, u32)> {
    let (bw, bh) = entry.base?;
    let ext = if entry.alpha { "png" } else { "jpg" };
    unsafe {
        load_tile(factory, &entry.dir.join(format!("base.{ext}")), bw, bh)
    }
    .map(|buf| (buf, bw, bh))
}

/// 读一个源坐标 crop（未旋转），返回未旋转 BGRA。
pub fn load_crop(
    factory: &IWICImagingFactory,
    entry: &Entry,
    crop: CropRect,
) -> Option<(Vec<u8>, u32, u32)> {
    if crop.w == 0
        || crop.h == 0
        || crop.x as u64 + crop.w as u64 > entry.w as u64
        || crop.y as u64 + crop.h as u64 > entry.h as u64
    {
        return None;
    }
    let stride = crop.w * 4;
    let mut out = vec![0u8; (stride * crop.h) as usize];
    let tx0 = crop.x / entry.tile;
    let ty0 = crop.y / entry.tile;
    let tx1 = (crop.x + crop.w - 1) / entry.tile;
    let ty1 = (crop.y + crop.h - 1) / entry.tile;
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let x = tx * entry.tile;
            let y = ty * entry.tile;
            let tw = (entry.w - x).min(entry.tile);
            let th = (entry.h - y).min(entry.tile);
            let ext = if entry.alpha { "png" } else { "jpg" };
            let file = entry.dir.join("full").join(format!("{tx}_{ty}.{ext}"));
            let tile = load_tile_cached(factory, &file, tw, th)?;
            let ix0 = crop.x.max(x);
            let iy0 = crop.y.max(y);
            let ix1 = (crop.x + crop.w).min(x + tw);
            let iy1 = (crop.y + crop.h).min(y + th);
            if ix1 <= ix0 || iy1 <= iy0 {
                continue;
            }
            let n = ((ix1 - ix0) * 4) as usize;
            for row in iy0..iy1 {
                let so = (((row - y) * tw + (ix0 - x)) * 4) as usize;
                let do_ = (((row - crop.y) * crop.w + (ix0 - crop.x)) * 4) as usize;
                out[do_..do_ + n].copy_from_slice(&tile[so..so + n]);
            }
        }
    }
    Some((out, crop.w, crop.h))
}

/// 启动后台清理：7 天未用或总量超过 2GB 的旧缓存删掉。
pub fn cleanup() {
    // 每次 build 后都全量扫盘没有意义；启动时和最多每 10 分钟各一次。
    let now = now_secs();
    let last = LAST_CLEANUP.swap(now, std::sync::atomic::Ordering::Relaxed);
    if now.saturating_sub(last) < CLEANUP_INTERVAL_SECS {
        return;
    }
    let Some(root) = root() else { return };
    let mut entries: Vec<(u64, u64, PathBuf)> = Vec::new();
    let Ok(rd) = fs::read_dir(&root) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if !ft.is_dir() {
            continue;
        }
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".tmp-") {
            if let Ok(m) = e.metadata() {
                if let Ok(t) = m.modified() {
                    if now.saturating_sub(t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(now)) > 86400 {
                        let _ = fs::remove_dir_all(e.path());
                    }
                }
            }
            continue;
        }
        let dir = e.path();
        let Some(meta) = read_meta(&dir) else {
            let _ = fs::remove_dir_all(&dir);
            continue;
        };
        let bytes = meta.bytes;
        let used = fs::read_to_string(dir.join("used"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .or_else(|| {
                fs::metadata(dir.join("meta.txt"))
                    .ok()?
                    .modified()
                    .ok()?
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs())
            })
            .unwrap_or(0);
        if now.saturating_sub(used) > MAX_AGE_SECS {
            let _ = fs::remove_dir_all(&dir);
            continue;
        }
        entries.push((used, bytes, dir));
    }
    let mut total: u64 = entries.iter().map(|(_, b, _)| *b).sum();
    if total <= MAX_BYTES {
        return;
    }
    entries.sort_by_key(|(used, _, _)| *used);
    for (_, bytes, dir) in entries {
        if total <= MAX_BYTES {
            break;
        }
        let _ = fs::remove_dir_all(&dir);
        total = total.saturating_sub(bytes);
    }
}

/// 给启动线程用：COM 初始化后清理，不阻塞 UI。
pub fn cleanup_thread() {
    std::thread::Builder::new()
        .name("tile-cache-clean".into())
        .spawn(|| unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            cleanup();
        })
        .ok();
}




// ---------------------------------------------------------------------------
// 后台全图 tile 缓存构建协调：同一路径只允许一个 builder；切图时可取消；
// 失败/被取消会清理状态，避免 UI 反复触发或 tile worker 并发全解。

struct BuildState {
    building: HashMap<PathBuf, Arc<AtomicU64>>,
    failed: HashMap<PathBuf, Instant>,
    tokens: Vec<(PathBuf, Arc<AtomicU64>)>,
}

static BUILD_STATE: std::sync::LazyLock<Mutex<BuildState>> = std::sync::LazyLock::new(|| {
    Mutex::new(BuildState {
        building: HashMap::new(),
        failed: HashMap::new(),
        tokens: Vec::new(),
    })
});

pub fn begin_build(path: &Path) -> Option<Arc<AtomicU64>> {
    let mut st = BUILD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if st.building.contains_key(path) {
        return None;
    }
    if let Some(t) = st.failed.get(path) {
        if t.elapsed() < Duration::from_secs(60) {
            return None;
        }
    }
    let token = Arc::new(AtomicU64::new(0));
    st.building.insert(path.to_path_buf(), token.clone());
    st.tokens.push((path.to_path_buf(), token.clone()));
    Some(token)
}

pub fn finish_build(path: &Path, ok: bool, canceled: bool) {
    let mut st = BUILD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.building.remove(path);
    st.tokens.retain(|(p, _)| p != path);
    if ok {
        st.failed.remove(path);
    } else if !canceled {
        st.failed.insert(path.to_path_buf(), Instant::now());
    }
}

pub fn is_building(path: &Path) -> bool {
    let st = BUILD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.building.contains_key(path)
}

pub fn recently_failed(path: &Path) -> bool {
    let st = BUILD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.failed
        .get(path)
        .map(|t| t.elapsed() < Duration::from_secs(60))
        .unwrap_or(false)
}

/// 切图/离开时取消所有在途 builder（全图解码无法中途打断，但会在解码后/切块间停止）。
pub fn cancel_builds() {
    let st = BUILD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    for (_, token) in st.tokens.iter() {
        token.store(1, Ordering::SeqCst);
    }
}
