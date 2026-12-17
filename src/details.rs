//! 详情面板的数据：文件信息 + 相机 EXIF（走 Windows 属性系统）。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::i18n::t;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToDouble, PropVariantToStringAlloc, PropVariantToUInt32,
    PROPVARIANT,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName, GPS_DEFAULT,
};

#[derive(Clone)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct Details {
    pub sections: Vec<Section>,
    pub gps: Vec<(String, String)>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn key(name: &str) -> Option<PROPERTYKEY> {
    let w = wide(name);
    let mut k = PROPERTYKEY::default();
    unsafe { PSGetPropertyKeyFromName(PCWSTR(w.as_ptr()), &mut k).ok()? };
    Some(k)
}

fn clear(pv: &mut PROPVARIANT) {
    unsafe {
        let _ = PropVariantClear(pv);
    }
}

fn prop_str(store: &IPropertyStore, name: &str) -> Option<String> {
    let k = key(name)?;
    let mut pv = unsafe { store.GetValue(&k).ok()? };
    let out = unsafe {
        PropVariantToStringAlloc(&pv).ok().and_then(|p: PWSTR| {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
            s
        })
    };
    clear(&mut pv);
    out.map(|s| s.trim().trim_end_matches('\0').to_string())
        .filter(|s| !s.is_empty())
}

fn prop_f64(store: &IPropertyStore, name: &str) -> Option<f64> {
    let k = key(name)?;
    let mut pv = unsafe { store.GetValue(&k).ok()? };
    let out = unsafe { PropVariantToDouble(&pv).ok() };
    clear(&mut pv);
    out.filter(|v| v.is_finite())
}

fn prop_u32(store: &IPropertyStore, name: &str) -> Option<u32> {
    let k = key(name)?;
    let mut pv = unsafe { store.GetValue(&k).ok()? };
    let out = unsafe { PropVariantToUInt32(&pv).ok() };
    clear(&mut pv);
    out
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn num(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v)
    } else {
        format!("{v:.1}")
    }
}

fn aperture(v: f64) -> String {
    format!("f/{}", num(v))
}

fn shutter(v: f64) -> String {
    if v <= 0.0 {
        return String::new();
    }
    if v >= 1.0 {
        format!("{} {}", num(v), t("秒", "s"))
    } else {
        format!("1/{} {}", (1.0 / v).round() as u32, t("秒", "s"))
    }
}

fn ev(v: f64) -> String {
    format!("{v:+.1} EV").replace("+0.0 EV", "0 EV")
}

fn metering(v: u32) -> Option<&'static str> {
    match v {
        1 => Some(t("平均", "Average")),
        2 => Some(t("中央重点", "Center-weighted")),
        3 => Some(t("点测光", "Spot")),
        4 => Some(t("多点", "Multi-point")),
        5 => Some(t("矩阵", "Matrix")),
        6 => Some(t("局部", "Partial")),
        _ => None,
    }
}

fn white_balance(v: u32) -> Option<&'static str> {
    match v {
        0 => Some(t("自动", "Auto")),
        1 => Some(t("手动", "Manual")),
        _ => None,
    }
}

fn program(v: u32) -> Option<&'static str> {
    match v {
        1 => Some(t("手动", "Manual")),
        2 => Some(t("标准", "Normal")),
        3 => Some(t("光圈优先", "Aperture priority")),
        4 => Some(t("快门优先", "Shutter priority")),
        5 => Some(t("创意", "Creative")),
        6 => Some(t("运动", "Action")),
        7 => Some(t("人像", "Portrait")),
        8 => Some(t("风景", "Landscape")),
        _ => None,
    }
}

fn orientation(v: u32) -> Option<&'static str> {
    match v {
        1 => Some(t("正常", "Normal")),
        3 => Some(t("旋转 180°", "Rotated 180°")),
        6 => Some(t("顺时针 90°", "Rotated 90° CW")),
        8 => Some(t("逆时针 90°", "Rotated 90° CCW")),
        _ => None,
    }
}

/// 空值 / “未知”“未定义”不进入详情面板，避免整段占位。
fn push(rows: &mut Vec<(String, String)>, label: &str, value: Option<&str>) {
    let Some(value) = value else { return };
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    let lo = value.to_ascii_lowercase();
    if matches!(
        lo.as_str(),
        "unknown" | "undefined" | "none" | "n/a" | "—" | "-"
    ) {
        return;
    }
    if matches!(value, "未知" | "未定义" | "无") {
        return;
    }
    rows.push((label.to_string(), value.to_string()));
}

/// 不引入本地时区依赖，按 UTC 显示文件时间；属性系统可用时优先用系统格式化。
fn format_time(time: Option<std::time::SystemTime>) -> String {
    time.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| {
            let secs = d.as_secs() as i64;
            let days = secs.div_euclid(86400);
            let rem = secs.rem_euclid(86400);
            let (y, m, d) = civil_from_days(days);
            format!(
                "{y:04}-{m:02}-{d:02} {:02}:{:02}",
                rem / 3600,
                (rem % 3600) / 60
            )
        })
        .unwrap_or_else(|| "—".into())
}

fn file_ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_uppercase())
        .unwrap_or_default()
}

fn file_name_and_path(path: &Path) -> (String, String) {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let path_text = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|p| format!("{}/{}", p.to_string_lossy(), name))
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    (name, path_text)
}

fn base_file_rows(path: &Path) -> Vec<(String, String)> {
    let ext = file_ext(path);
    let meta = std::fs::metadata(path).ok();
    let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified = format_time(meta.as_ref().and_then(|m| m.modified().ok()));
    let created = format_time(meta.as_ref().and_then(|m| m.created().ok()));
    let (name, path_text) = file_name_and_path(path);
    let mut rows = vec![
        (t("名称", "Name").to_string(), name),
        (t("路径", "Path").to_string(), path_text),
        (t("大小", "Size").to_string(), size_text(bytes)),
        (t("修改时间", "Modified").to_string(), modified),
        (t("创建时间", "Created").to_string(), created),
        (
            t("格式", "Format").to_string(),
            if ext.is_empty() {
                "—".into()
            } else {
                ext
            },
        ),
    ];
    if crate::raw::is_raw(path) {
        rows.push((
            t("预览", "Preview").to_string(),
            t("RAW 内嵌 JPEG", "RAW embedded JPEG").to_string(),
        ));
    }
    rows
}

/// 只读文件系统元数据的轻量详情，供切图瞬间同步占位；不打开属性系统/EXIF。
pub fn load_file(path: &Path) -> Details {
    Details {
        sections: vec![Section {
            title: t("文件", "File"),
            rows: base_file_rows(path),
        }],
        gps: Vec::new(),
    }
}

/// 把当前帧的显示尺寸写入文件段；尺寸在渲染时注入，便于提前发起详情请求。
pub fn attach_dims(mut details: Details, dims: (u32, u32)) -> Details {
    if dims.0 == 0 || dims.1 == 0 {
        return details;
    }
    let label = t("图片尺寸", "Dimensions").to_string();
    let value = format!(
        "{} × {} ({:.1} MP)",
        dims.0,
        dims.1,
        dims.0 as f64 * dims.1 as f64 / 1e6
    );
    if let Some(file) = details.sections.first_mut() {
        if let Some(row) = file.rows.iter_mut().find(|(k, _)| k == &label) {
            row.1 = value;
        } else {
            let pos = file.rows.len().min(5);
            file.rows.insert(pos, (label, value));
        }
    }
    details
}

pub fn load(path: &Path) -> Details {
    let wide_path = wide(&path.as_os_str().to_string_lossy());
    let store: Option<IPropertyStore> = unsafe {
        SHGetPropertyStoreFromParsingName(PCWSTR(wide_path.as_ptr()), None, GPS_DEFAULT).ok()
    };
    let mut sections = Vec::new();
    let mut file_rows = base_file_rows(path);
    let modified = store
        .as_ref()
        .and_then(|s| prop_str(s, "System.DateModified"));
    let created = store
        .as_ref()
        .and_then(|s| prop_str(s, "System.DateCreated"));
    let modified_label = t("修改时间", "Modified");
    let created_label = t("创建时间", "Created");
    for (label, value) in file_rows.iter_mut() {
        if let Some(v) = modified.as_ref().filter(|_| label == modified_label) {
            *value = v.clone();
        } else if let Some(v) = created.as_ref().filter(|_| label == created_label) {
            *value = v.clone();
        }
    }
    if let Some(store) = &store {
        if let Some(date) = prop_str(store, "System.Photo.DateTaken") {
            file_rows.push((t("拍摄时间", "Taken").to_string(), date));
        }
        if let (Some(h), Some(v)) = (
            prop_f64(store, "System.Image.HorizontalResolution"),
            prop_f64(store, "System.Image.VerticalResolution"),
        ) {
            if h > 0.0 || v > 0.0 {
                file_rows.push((
                    t("分辨率", "Resolution").to_string(),
                    format!("{} × {} dpi", num(h), num(v)),
                ));
            }
        }
        if let Some(cs) = prop_str(store, "System.Image.ColorSpace") {
            if !cs.chars().all(|c| c.is_ascii_digit()) {
                file_rows.push((t("颜色空间", "Color space").to_string(), cs));
            }
        }
    }
    sections.push(Section {
        title: t("文件", "File"),
        rows: file_rows,
    });

    let mut shoot: Vec<(String, String)> = Vec::new();
    let mut gps = Vec::new();
    let mut has_capture = false;
    if let Some(store) = &store {
        let make = prop_str(store, "System.Photo.CameraManufacturer");
        let model = prop_str(store, "System.Photo.CameraModel");
        let camera = match (make, model) {
            (Some(m), Some(d)) => {
                if d.starts_with(&m) {
                    d
                } else {
                    format!("{m} {d}")
                }
            }
            (Some(m), None) => m,
            (None, Some(d)) => d,
            _ => String::new(),
        };
        if !camera.is_empty() {
            shoot.push((t("相机", "Camera").to_string(), camera));
            has_capture = true;
        }
        if let Some(v) = prop_str(store, "System.Photo.LensModel") {
            push(&mut shoot, t("镜头", "Lens"), Some(&v));
            has_capture = true;
        }
        if let Some(v) = prop_f64(store, "System.Photo.FocalLength") {
            if v > 0.0 {
                shoot.push((
                    t("焦距", "Focal length").to_string(),
                    format!("{} mm", num(v)),
                ));
                has_capture = true;
            }
        }
        if let Some(v) = prop_u32(store, "System.Photo.FocalLengthInFilm") {
            if v > 0 {
                shoot.push((t("等效焦距", "35mm equiv.").to_string(), format!("{v} mm")));
                has_capture = true;
            }
        }
        if let Some(v) = prop_f64(store, "System.Photo.FNumber") {
            if v > 0.0 {
                shoot.push((t("光圈", "Aperture").to_string(), aperture(v)));
                has_capture = true;
            }
        }
        if let Some(v) = prop_f64(store, "System.Photo.ExposureTime") {
            let s = shutter(v);
            if !s.is_empty() {
                shoot.push((t("快门", "Shutter").to_string(), s));
                has_capture = true;
            }
        }
        if let Some(v) = prop_u32(store, "System.Photo.ISOSpeed") {
            if v > 0 {
                shoot.push(("ISO".to_string(), v.to_string()));
                has_capture = true;
            }
        }
        if let Some(v) = prop_f64(store, "System.Photo.ExposureBias") {
            shoot.push((t("曝光补偿", "Exposure comp.").to_string(), ev(v)));
        }
        if let Some(v) = prop_u32(store, "System.Photo.MeteringMode") {
            push(&mut shoot, t("测光", "Metering"), metering(v));
        }
        if let Some(v) = prop_u32(store, "System.Photo.Flash") {
            let fired = v & 1 != 0;
            shoot.push((
                t("闪光灯", "Flash").to_string(),
                if fired {
                    t("已闪光", "Fired")
                } else {
                    t("未闪光", "Not fired")
                }
                .into(),
            ));
        }
        if let Some(v) = prop_u32(store, "System.Photo.WhiteBalance") {
            push(&mut shoot, t("白平衡", "White balance"), white_balance(v));
        }
        if let Some(v) = prop_u32(store, "System.Photo.ExposureProgram") {
            push(&mut shoot, t("曝光程序", "Program"), program(v));
        }
        if let Some(v) = prop_u32(store, "System.Photo.Orientation") {
            push(&mut shoot, t("方向", "Orientation"), orientation(v));
        }

        let lat = prop_f64(store, "System.GPS.Latitude");
        let lon = prop_f64(store, "System.GPS.Longitude");
        // 没有 GPS 时属性系统常返回 0,0；这不是有效位置。
        if let (Some(lat), Some(lon)) = (lat, lon) {
            if lat.abs() < 1e-7 && lon.abs() < 1e-7 {
                // skip
            } else {
                gps.push((
                    t("坐标", "Coordinates").to_string(),
                    format!("{lat:.6}, {lon:.6}"),
                ));
                if let Some(alt) = prop_f64(store, "System.GPS.Altitude") {
                    gps.push((t("海拔", "Altitude").to_string(), format!("{} m", num(alt))));
                }
                if let Some(dir) = prop_f64(store, "System.GPS.ImgDirection") {
                    gps.push((t("方向", "Direction").to_string(), format!("{}°", num(dir))));
                }
            }
        }
    }
    // 没有真正的拍摄信息就不显示“拍摄”段。
    // Windows 属性系统对无 EXIF 文件也会返回 0/自动/未闪光等默认值，不能当真实数据。
    if has_capture && !shoot.is_empty() {
        sections.push(Section {
            title: t("拍摄", "Camera"),
            rows: shoot,
        });
    }

    Details { sections, gps }
}

/// days since Unix epoch -> civil date (Howard Hinnant's algorithm)
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + if m <= 2 { 1 } else { 0 }) as i32, m, d)
}


pub type DetailsCacheKey = (std::path::PathBuf, u64, u64);

pub fn cache_key(path: &Path) -> DetailsCacheKey {
    let stamp = crate::probe::stamp(path).unwrap_or((0, 0));
    (path.to_path_buf(), stamp.0, stamp.1)
}

enum DetailsJob {
    Current(std::path::PathBuf),
    Prefetch(Vec<std::path::PathBuf>),
}

pub struct DetailsWorker {
    tx: Sender<DetailsJob>,
    rx: Receiver<(DetailsCacheKey, Details)>,
}

impl DetailsWorker {
    pub fn spawn() -> Self {
        let (tx, job_rx) = channel::<DetailsJob>();
        let (evt_tx, rx) = channel::<(DetailsCacheKey, Details)>();
        std::thread::Builder::new()
            .name("details".into())
            .spawn(move || {
                crate::threading::background_current(true, true);
                let _ = unsafe {
                    windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                    )
                };
                let mut prefetch: VecDeque<std::path::PathBuf> = VecDeque::new();
                loop {
                    let mut current: Option<std::path::PathBuf> = None;
                    // 没有预取任务时阻塞等待；有预取时也先看队列里有没有新的当前图请求。
                    if prefetch.is_empty() {
                        match job_rx.recv() {
                            Ok(DetailsJob::Current(path)) => current = Some(path),
                            Ok(DetailsJob::Prefetch(paths)) => {
                                for p in paths {
                                    if !prefetch.contains(&p) {
                                        prefetch.push_back(p);
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    // 当前图请求优先于邻居预取；连续切图时合并为最新一张。
                    while let Ok(job) = job_rx.try_recv() {
                        match job {
                            DetailsJob::Current(path) => {
                                current = Some(path);
                                prefetch.clear();
                            }
                            DetailsJob::Prefetch(paths) => {
                                if current.is_none() {
                                    for p in paths {
                                        if !prefetch.contains(&p) {
                                            prefetch.push_back(p);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let path = match current {
                        Some(path) => path,
                        None => match prefetch.pop_front() {
                            Some(path) => path,
                            None => continue,
                        },
                    };
                    let key = cache_key(&path);
                    let details = load(&path);
                    let _ = evt_tx.send((key, details));
                }
            })
            .ok();
        Self { tx, rx }
    }

    pub fn request(&self, path: std::path::PathBuf) {
        let _ = self.tx.send(DetailsJob::Current(path));
    }

    pub fn prefetch(&self, paths: Vec<std::path::PathBuf>) {
        if !paths.is_empty() {
            let _ = self.tx.send(DetailsJob::Prefetch(paths));
        }
    }

    pub fn try_recv(&self) -> Option<(DetailsCacheKey, Details)> {
        self.rx.try_recv().ok()
    }
}
