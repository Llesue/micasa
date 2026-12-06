//! 详情面板的数据：文件信息 + 相机 EXIF（走 Windows 属性系统）。

use std::path::Path;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToDouble, PropVariantToStringAlloc, PropVariantToUInt32,
    PROPVARIANT,
};
use windows::Win32::System::Com::CoTaskMemFree;
use crate::i18n::t;
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, PSGetPropertyKeyFromName, SHGetPropertyStoreFromParsingName, GPS_DEFAULT,
};

pub struct Section {
    pub title: &'static str,
    pub rows: Vec<(String, String)>,
}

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

fn metering(v: u32) -> &'static str {
    match v {
        1 => t("平均", "Average"),
        2 => t("中央重点", "Center-weighted"),
        3 => t("点测光", "Spot"),
        4 => t("多点", "Multi-point"),
        5 => t("矩阵", "Matrix"),
        6 => t("局部", "Partial"),
        _ => t("未知", "Unknown"),
    }
}

fn white_balance(v: u32) -> &'static str {
    match v {
        0 => t("自动", "Auto"),
        1 => t("手动", "Manual"),
        _ => t("未知", "Unknown"),
    }
}

fn program(v: u32) -> &'static str {
    match v {
        1 => t("手动", "Manual"),
        2 => t("标准", "Normal"),
        3 => t("光圈优先", "Aperture priority"),
        4 => t("快门优先", "Shutter priority"),
        5 => t("创意", "Creative"),
        6 => t("运动", "Action"),
        7 => t("人像", "Portrait"),
        8 => t("风景", "Landscape"),
        _ => t("未定义", "Undefined"),
    }
}

fn orientation(v: u32) -> &'static str {
    match v {
        1 => t("正常", "Normal"),
        3 => t("旋转 180°", "Rotated 180°"),
        6 => t("顺时针 90°", "Rotated 90° CW"),
        8 => t("逆时针 90°", "Rotated 90° CCW"),
        _ => t("未知", "Unknown"),
    }
}

pub fn load(path: &Path, dims: (u32, u32)) -> Details {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_uppercase())
        .unwrap_or_default();
    let meta = std::fs::metadata(path).ok();
    let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| {
            // 不引入本地时区依赖，显示 UTC 时间；属性系统可用时优先用系统格式化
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
        .unwrap_or_else(|| "—".into());

    let wide_path = wide(&path.as_os_str().to_string_lossy());
    let store: Option<IPropertyStore> = unsafe {
        SHGetPropertyStoreFromParsingName(PCWSTR(wide_path.as_ptr()), None, GPS_DEFAULT).ok()
    };
    let modified = store
        .as_ref()
        .and_then(|s| prop_str(s, "System.DateModified"))
        .unwrap_or(modified);

    let mut sections = Vec::new();
    let mut file_rows = vec![
        (t("大小", "Size").to_string(), size_text(bytes)),
        (t("修改时间", "Modified").to_string(), modified),
        (t("格式", "Format").to_string(), if ext.is_empty() { "—".into() } else { ext }),
        (
            t("尺寸", "Dimensions").to_string(),
            format!(
                "{} × {} ({:.1} MP)",
                dims.0,
                dims.1,
                dims.0 as f64 * dims.1 as f64 / 1e6
            ),
        ),
    ];
    if let Some(store) = &store {
        if let Some(date) = prop_str(store, "System.Photo.DateTaken") {
            file_rows.push((t("拍摄时间", "Taken").to_string(), date));
        }
        if let (Some(h), Some(v)) = (
            prop_f64(store, "System.Image.HorizontalResolution"),
            prop_f64(store, "System.Image.VerticalResolution"),
        ) {
            if h > 0.0 || v > 0.0 {
                file_rows.push((t("分辨率", "Resolution").to_string(), format!("{} × {} dpi", num(h), num(v))));
            }
        }
        if let Some(cs) = prop_str(store, "System.Image.ColorSpace") {
            if !cs.chars().all(|c| c.is_ascii_digit()) {
                file_rows.push((t("色彩空间", "Color space").to_string(), cs));
            }
        }
    }
    sections.push(Section { title: t("文件", "File"), rows: file_rows });

    let mut shoot = Vec::new();
    let mut gps = Vec::new();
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
        }
        if let Some(v) = prop_str(store, "System.Photo.LensModel") {
            shoot.push((t("镜头", "Lens").to_string(), v));
        }
        if let Some(v) = prop_f64(store, "System.Photo.FocalLength") {
            if v > 0.0 {
                shoot.push((t("焦距", "Focal length").to_string(), format!("{} mm", num(v))));
            }
        }
        if let Some(v) = prop_u32(store, "System.Photo.FocalLengthInFilm") {
            if v > 0 {
                shoot.push((t("等效焦距", "35mm equiv.").to_string(), format!("{v} mm")));
            }
        }
        if let Some(v) = prop_f64(store, "System.Photo.FNumber") {
            if v > 0.0 {
                shoot.push((t("光圈", "Aperture").to_string(), aperture(v)));
            }
        }
        if let Some(v) = prop_f64(store, "System.Photo.ExposureTime") {
            let s = shutter(v);
            if !s.is_empty() {
                shoot.push((t("快门", "Shutter").to_string(), s));
            }
        }
        if let Some(v) = prop_u32(store, "System.Photo.ISOSpeed") {
            if v > 0 {
                shoot.push(("ISO".to_string(), v.to_string()));
            }
        }
        if let Some(v) = prop_f64(store, "System.Photo.ExposureBias") {
            shoot.push((t("曝光补偿", "Exposure comp.").to_string(), ev(v)));
        }
        if let Some(v) = prop_u32(store, "System.Photo.MeteringMode") {
            shoot.push((t("测光", "Metering").to_string(), metering(v).into()));
        }
        if let Some(v) = prop_u32(store, "System.Photo.Flash") {
            let fired = v & 1 != 0;
            shoot.push((t("闪光灯", "Flash").to_string(), if fired { t("已闪光", "Fired") } else { t("未闪光", "Not fired") }.into()));
        }
        if let Some(v) = prop_u32(store, "System.Photo.WhiteBalance") {
            shoot.push((t("白平衡", "White balance").to_string(), white_balance(v).into()));
        }
        if let Some(v) = prop_u32(store, "System.Photo.ExposureProgram") {
            shoot.push((t("曝光程序", "Program").to_string(), program(v).into()));
        }
        if let Some(v) = prop_u32(store, "System.Photo.Orientation") {
            shoot.push((t("方向", "Orientation").to_string(), orientation(v).into()));
        }

        let lat = prop_f64(store, "System.GPS.Latitude");
        let lon = prop_f64(store, "System.GPS.Longitude");
        if let (Some(lat), Some(lon)) = (lat, lon) {
            gps.push((t("坐标", "Coordinates").to_string(), format!("{lat:.6}, {lon:.6}")));
            if let Some(alt) = prop_f64(store, "System.GPS.Altitude") {
                gps.push((t("海拔", "Altitude").to_string(), format!("{} m", num(alt))));
            }
            if let Some(dir) = prop_f64(store, "System.GPS.ImgDirection") {
                gps.push((t("方向", "Direction").to_string(), format!("{}°", num(dir))));
            }
        }
    }
    if shoot.is_empty() {
        shoot.push((t("拍摄信息", "Capture info").to_string(), t("无（或格式不支持 EXIF）", "None (or EXIF unsupported)").into()));
    }
    sections.push(Section { title: t("拍摄", "Camera"), rows: shoot });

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
