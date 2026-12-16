//! 用户设置的读写。纯文本 INI，便携模式优先。

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AlphaBg {
    None,
    CheckerLight,
    CheckerDark,
    Black,
    White,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImageAnim {
    System,
    On,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverlayIdle {
    S1,
    S2_5,
    S5,
    Never,
}

impl OverlayIdle {
    pub fn duration(self) -> Option<std::time::Duration> {
        match self {
            OverlayIdle::S1 => Some(std::time::Duration::from_secs(1)),
            OverlayIdle::S2_5 => Some(std::time::Duration::from_millis(2500)),
            OverlayIdle::S5 => Some(std::time::Duration::from_secs(5)),
            OverlayIdle::Never => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WheelMode {
    Zoom,
    Page,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenZoom {
    Smart,
    Fit,
    Actual,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SolidColor {
    Black,
    Charcoal,
    Navy,
    Forest,
    Purple,
    Brown,
    Custom(u8, u8, u8),
}

impl SolidColor {
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            SolidColor::Black => (6, 6, 8),
            SolidColor::Charcoal => (48, 48, 54),
            SolidColor::Navy => (28, 48, 78),
            SolidColor::Forest => (26, 62, 48),
            SolidColor::Purple => (50, 36, 72),
            SolidColor::Brown => (62, 42, 30),
            SolidColor::Custom(r, g, b) => (r, g, b),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "black" => Some(SolidColor::Black),
            "charcoal" => Some(SolidColor::Charcoal),
            "navy" => Some(SolidColor::Navy),
            "forest" => Some(SolidColor::Forest),
            "purple" => Some(SolidColor::Purple),
            "brown" => Some(SolidColor::Brown),
            other => {
                let hex = other.strip_prefix('#')?;
                if hex.len() != 6 {
                    return None;
                }
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(SolidColor::Custom(r, g, b))
            }
        }
    }

    pub fn save_str(self) -> String {
        match self {
            SolidColor::Black => "black".to_string(),
            SolidColor::Charcoal => "charcoal".to_string(),
            SolidColor::Navy => "navy".to_string(),
            SolidColor::Forest => "forest".to_string(),
            SolidColor::Purple => "purple".to_string(),
            SolidColor::Brown => "brown".to_string(),
            SolidColor::Custom(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BackgroundMode {
    Acrylic,
    Glass,
    ImageBlur,
    Solid,
}

pub struct FormatGroup {
    pub key: &'static str,
    pub exts: &'static [&'static str],
}

/// 顺序必须和 Settings::formats 的下标一致。
pub const FORMAT_GROUPS: &[FormatGroup] = &[
    // 默认开启的格式放前面；默认关闭的格式统一放到最后。
    FormatGroup { key: "jpeg", exts: &["jpg", "jpeg", "jpe", "jfif"] },
    FormatGroup { key: "png", exts: &["png", "apng"] },
    FormatGroup { key: "gif", exts: &["gif"] },
    FormatGroup { key: "bmp", exts: &["bmp"] },
    FormatGroup { key: "tiff", exts: &["tif", "tiff"] },
    FormatGroup { key: "webp", exts: &["webp"] },
    FormatGroup { key: "ico", exts: &["ico"] },
    FormatGroup { key: "jxr", exts: &["jxr", "wdp", "hdp"] },
    FormatGroup { key: "dds", exts: &["dds"] },
    FormatGroup { key: "svg", exts: &["svg", "svgz"] },
    // WebP 动画和静态 WebP 共用 .webp 扩展名，靠文件头区分；不参与 allows_ext
    FormatGroup { key: "webp_anim", exts: &[] },
    FormatGroup { key: "heic", exts: &["heic", "heif"] },
    FormatGroup { key: "avif", exts: &["avif"] },
    FormatGroup {
        key: "raw",
        exts: &[
            "cr2", "cr3", "nef", "nrw", "arw", "sr2", "srf", "raf", "dng", "orf", "rw2", "rwl",
            "pef", "srw", "3fr", "iiq",
        ],
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowMemory {
    /// 1 = normal, 3 = maximized
    pub show: i32,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone)]
pub struct Settings {
    pub lang: crate::i18n::Lang,
    pub alpha_bg: AlphaBg,
    pub image_anim: ImageAnim,
    pub formats: [bool; FORMAT_GROUPS.len()],
    pub overlay_idle: OverlayIdle,
    pub wheel: WheelMode,
    pub wrap: bool,
    pub nav_bar: bool,
    pub details_default: bool,
    pub start_fullscreen: bool,
    pub remember_window: bool,
    pub always_on_top: bool,
    pub window_memory: Option<WindowMemory>,
    pub open_zoom: OpenZoom,
    pub background: BackgroundMode,
    pub acrylic_color: SolidColor,
    pub acrylic_opacity: f32,
    pub acrylic_noise: f32,
    pub acrylic_blur: f32,
    pub glass_color: SolidColor,
    pub glass_opacity: f32,
    pub glass_blur: f32,
    pub image_blur: f32,
    pub solid_color: SolidColor,
    pub solid_opacity: f32,
    pub cache_auto: bool,
    pub cache_trigger_ms: u32,
    pub cache_ms_per_mp: [f32; 4],
    pub cache_samples: [u32; 4],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: crate::i18n::Lang::Zh,
            alpha_bg: AlphaBg::None,
            image_anim: ImageAnim::System,
            formats: default_formats(),
            overlay_idle: OverlayIdle::S2_5,
            wheel: WheelMode::Zoom,
            wrap: false,
            nav_bar: false,
            details_default: false,
            start_fullscreen: true,
            remember_window: true,
            always_on_top: false,
            window_memory: None,
            open_zoom: OpenZoom::Smart,
            background: BackgroundMode::Acrylic,
            acrylic_color: SolidColor::Black,
            acrylic_opacity: 0.7,
            acrylic_noise: 0.2,
            acrylic_blur: 0.5,
            glass_color: SolidColor::Black,
            glass_opacity: 0.7,
            glass_blur: 0.3,
            image_blur: 0.5,
            solid_color: SolidColor::Black,
            solid_opacity: 0.7,
            cache_auto: true,
            cache_trigger_ms: 500,
            cache_ms_per_mp: [8.0, 20.0, 3.0, 4.0],
            cache_samples: [0; 4],
        }
    }
}

/// WebP / HEIC / AVIF 都依赖系统扩展，默认不勾选；
/// 用户显式打开这些文件仍然可以查看，只是不参与文件夹浏览。
fn default_formats() -> [bool; FORMAT_GROUPS.len()] {
    let mut formats = [true; FORMAT_GROUPS.len()];
    for (i, group) in FORMAT_GROUPS.iter().enumerate() {
        if matches!(group.key, "webp_anim" | "heic" | "avif" | "raw") {
            formats[i] = false;
        }
    }
    formats
}

impl ImageAnim {
    pub fn enabled(self, system: bool) -> bool {
        match self {
            ImageAnim::System => system,
            ImageAnim::On => true,
            ImageAnim::Off => false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Self::default();
        let Ok(text) = std::fs::read_to_string(config_path()) else {
            crate::i18n::set(s.lang);
            return s;
        };
        let mut version = 0u32;
        let mut legacy_fs_black = false;
        let mut window_saved = false;
        let mut window = WindowMemory {
            show: 1,
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "version" => {
                    version = value.parse().unwrap_or(0);
                }
                "lang" => {
                    s.lang = if value.eq_ignore_ascii_case("en") {
                        crate::i18n::Lang::En
                    } else {
                        crate::i18n::Lang::Zh
                    };
                }
                "alpha_bg" => {
                    s.alpha_bg = match value {
                        "checker_light" => AlphaBg::CheckerLight,
                        "checker_dark" => AlphaBg::CheckerDark,
                        "black" => AlphaBg::Black,
                        "white" => AlphaBg::White,
                        _ => AlphaBg::None,
                    };
                }
                "image_anim" => {
                    s.image_anim = match value {
                        "on" => ImageAnim::On,
                        "off" => ImageAnim::Off,
                        _ => ImageAnim::System,
                    };
                }
                "cache_auto" => {
                    s.cache_auto = matches!(value, "1" | "true" | "yes" | "on");
                }
                "cache_trigger_ms" => {
                    s.cache_trigger_ms = value.parse::<u32>().unwrap_or(500).clamp(0, 5000);
                }
                "cache_ms_mp_progressive" => {
                    s.cache_ms_per_mp[0] = value.parse::<f32>().unwrap_or(8.0).clamp(0.05, 1000.0);
                }
                "cache_ms_mp_tiff" => {
                    s.cache_ms_per_mp[1] = value.parse::<f32>().unwrap_or(20.0).clamp(0.05, 1000.0);
                }
                "cache_ms_mp_png" => {
                    s.cache_ms_per_mp[2] = value.parse::<f32>().unwrap_or(3.0).clamp(0.05, 1000.0);
                }
                "cache_ms_mp_other" => {
                    s.cache_ms_per_mp[3] = value.parse::<f32>().unwrap_or(4.0).clamp(0.05, 1000.0);
                }
                "cache_samples_progressive" => {
                    s.cache_samples[0] = value.parse().unwrap_or(0);
                }
                "cache_samples_tiff" => {
                    s.cache_samples[1] = value.parse().unwrap_or(0);
                }
                "cache_samples_png" => {
                    s.cache_samples[2] = value.parse().unwrap_or(0);
                }
                "cache_samples_other" => {
                    s.cache_samples[3] = value.parse().unwrap_or(0);
                }
                "formats" => {
                    s.formats = [false; FORMAT_GROUPS.len()];
                    for item in value.split(',') {
                        if let Some(i) = FORMAT_GROUPS.iter().position(|g| g.key == item.trim()) {
                            s.formats[i] = true;
                        }
                    }
                }
                "overlay_idle" => {
                    s.overlay_idle = match value {
                        "1" => OverlayIdle::S1,
                        "5" => OverlayIdle::S5,
                        "never" => OverlayIdle::Never,
                        _ => OverlayIdle::S2_5,
                    };
                }
                "wheel" => {
                    s.wheel = if value == "page" { WheelMode::Page } else { WheelMode::Zoom };
                }
                "wrap" => {
                    s.wrap = matches!(value, "1" | "true" | "yes" | "on");
                }
                "nav_bar" => {
                    s.nav_bar = matches!(value, "1" | "true" | "yes" | "on");
                }
                "details_default" => {
                    s.details_default = matches!(value, "1" | "true" | "yes" | "on");
                }
                "start_fullscreen" => {
                    s.start_fullscreen = !matches!(value, "0" | "false" | "no" | "off");
                }
                "remember_window" => {
                    s.remember_window = !matches!(value, "0" | "false" | "no" | "off");
                }
                "always_on_top" => {
                    s.always_on_top = matches!(value, "1" | "true" | "yes" | "on");
                }
                "window_saved" => {
                    window_saved = matches!(value, "1" | "true" | "yes" | "on");
                }
                "window_show" => {
                    window.show = value.parse().unwrap_or(1).clamp(1, 3);
                }
                "window_left" => {
                    window.left = value.parse().unwrap_or(0);
                }
                "window_top" => {
                    window.top = value.parse().unwrap_or(0);
                }
                "window_right" => {
                    window.right = value.parse().unwrap_or(0);
                }
                "window_bottom" => {
                    window.bottom = value.parse().unwrap_or(0);
                }
                "open_zoom" => {
                    s.open_zoom = match value {
                        "fit" => OpenZoom::Fit,
                        "actual" => OpenZoom::Actual,
                        _ => OpenZoom::Smart,
                    };
                }
                "fs_bg" => {
                    legacy_fs_black = value == "black";
                }
                "background" => {
                    s.background = match value {
                        "glass" => BackgroundMode::Glass,
                        "image_blur" => BackgroundMode::ImageBlur,
                        "solid" | "black" => BackgroundMode::Solid,
                        // v10：Mica / Mica Alt / 带色亚克力统一回退到亚克力
                        "mica" | "mica_alt" | "tinted_acrylic" => BackgroundMode::Acrylic,
                        _ => BackgroundMode::Acrylic,
                    };
                }
                "acrylic_color" => {
                    if let Some(c) = SolidColor::parse(value) {
                        s.acrylic_color = c;
                    }
                }
                "acrylic_opacity" => {
                    s.acrylic_opacity = value.parse::<f32>().unwrap_or(0.7).clamp(0.0, 1.0);
                }
                "acrylic_noise" => {
                    s.acrylic_noise = value.parse::<f32>().unwrap_or(0.2).clamp(0.0, 1.0);
                }
                "acrylic_blur" => {
                    s.acrylic_blur = value.parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0);
                }
                "glass_color" => {
                    if let Some(c) = SolidColor::parse(value) {
                        s.glass_color = c;
                    }
                }
                "glass_opacity" => {
                    s.glass_opacity = value.parse::<f32>().unwrap_or(0.7).clamp(0.0, 1.0);
                }
                "glass_blur" => {
                    s.glass_blur = value.parse::<f32>().unwrap_or(0.3).clamp(0.0, 1.0);
                }
                "image_blur" => {
                    s.image_blur = value.parse::<f32>().unwrap_or(0.5).clamp(0.0, 1.0);
                }
                "solid_color" => {
                    if let Some(c) = SolidColor::parse(value) {
                        s.solid_color = c;
                    }
                }
                "solid_opacity" => {
                    s.solid_opacity = value.parse::<f32>().unwrap_or(0.7).clamp(0.0, 1.0);
                }
                _ => {}
            }
        }
        // v1 的默认行为是 fit；升级到智能打开后，老配置里自动写入的 fit
        // 不应继续把用户锁在旧行为上。用户之后手动选 fit 会以 v2 保存。
        let mut migrated = false;
        if version < 2 && s.open_zoom == OpenZoom::Fit {
            s.open_zoom = OpenZoom::Smart;
            crate::log::line("settings migrate: open_zoom fit -> smart");
            migrated = true;
        }
        if version < 3 {
            // SVG 是 v3 新增格式，老配置里默认打开
            if let Some(i) = FORMAT_GROUPS.iter().position(|g| g.key == "svg") {
                s.formats[i] = true;
            }
            migrated = true;
        }
        if version < 4 {
            // 依赖扩展的格式里，动画/HEIC/AVIF 默认关闭；静态 WebP 保留
            for (i, group) in FORMAT_GROUPS.iter().enumerate() {
                if matches!(group.key, "webp_anim" | "heic" | "avif") {
                    s.formats[i] = false;
                }
            }
            if !s.formats.iter().any(|v| *v) {
                if let Some(i) = FORMAT_GROUPS.iter().position(|g| g.key == "jpeg") {
                    s.formats[i] = true;
                }
            }
            crate::log::line("settings migrate: disable extension formats");
            migrated = true;
        }
        if version < 5 {
            // WebP 扩展免费，静态 WebP 默认打开
            if let Some(i) = FORMAT_GROUPS.iter().position(|g| g.key == "webp") {
                s.formats[i] = true;
            }
            migrated = true;
        }
        if version < 6 {
            // CR2 预览是 v6 新增格式，老配置默认打开
            if let Some(i) = FORMAT_GROUPS.iter().position(|g| g.key == "cr2") {
                s.formats[i] = true;
            }
            migrated = true;
        }
        if version < 7 {
            // v7 新增背景模式，默认亚克力
            s.background = BackgroundMode::Acrylic;
            migrated = true;
        }
        if version < 8 {
            // v8：常见 RAW 合并为一个默认关闭的预览格式组
            if let Some(i) = FORMAT_GROUPS.iter().position(|g| g.key == "raw") {
                s.formats[i] = false;
            }
            migrated = true;
        }
        if version < 9 {
            // v9：合并“全屏背景”到统一背景模式；旧的纯黑全屏迁移为纯黑背景
            if legacy_fs_black {
                s.background = BackgroundMode::Solid;
                crate::log::line("settings migrate: fullscreen black -> background solid");
            }
            migrated = true;
        }
        if version < 10 {
            // v10：删除 Mica / Mica Alt / 带色亚克力；统一背景调节参数。
            if matches!(s.background, BackgroundMode::Acrylic) {
                // 旧 tinted_acrylic 的 tint 已由上面的 tint 键读入。
                crate::log::line("settings migrate: background v10");
            }
            migrated = true;
        }
        if version < 13 {
            // v13：亚克力去掉调节项；图片模糊曾被换成毛玻璃（现已恢复为独立模式）；纯黑改成纯色。
            crate::log::line("settings migrate: background v13");
            migrated = true;
        }
        if version < 14 {
            // v14：毛玻璃也支持颜色/不透明度；纯色不透明度默认改为 80%。
            if (s.solid_opacity - 1.0).abs() < 0.0001 {
                s.solid_opacity = 0.8;
            }
            crate::log::line("settings migrate: background v14");
            migrated = true;
        }
        if version < 15 {
            // v15：亚克力也支持颜色/不透明度；旧配置统一用默认黑色 80%。
            s.acrylic_color = SolidColor::Black;
            s.acrylic_opacity = 0.8;
            crate::log::line("settings migrate: background v15");
            migrated = true;
        }
        if version < 16 {
            // v16：亚克力噪点/模糊强度、毛玻璃模糊强度；新配置默认 50%。
            crate::log::line("settings migrate: background v16");
            migrated = true;
        }
        if version < 17 {
            // v17：新默认值（70% / 20% / 30%）；只迁移仍是旧默认值的项，自定义值保留。
            let is = |v: f32, old: f32| (v - old).abs() < 0.0005;
            if is(s.acrylic_opacity, 0.8) {
                s.acrylic_opacity = 0.7;
            }
            if is(s.acrylic_noise, 0.5) {
                s.acrylic_noise = 0.2;
            }
            if is(s.glass_opacity, 0.8) {
                s.glass_opacity = 0.7;
            }
            if is(s.glass_blur, 0.5) {
                s.glass_blur = 0.3;
            }
            if is(s.solid_opacity, 0.8) {
                s.solid_opacity = 0.7;
            }
            crate::log::line("settings migrate: background v17");
            migrated = true;
        }
        if version < 18 {
            // v18：新增总是置顶（默认关闭）。
            crate::log::line("settings migrate: always_on_top v18");
            migrated = true;
        }
        if version < 19 {
            // v19：恢复图片模糊背景，新增模糊度 image_blur。
            crate::log::line("settings migrate: image_blur v19");
            migrated = true;
        }
        if window_saved
            && window.right > window.left + 100
            && window.bottom > window.top + 80
        {
            s.window_memory = Some(window);
        }
        crate::i18n::set(s.lang);
        if migrated {
            s.save();
        }
        s
    }

    pub fn save(&self) {
        let path = config_path();
        crate::i18n::set(self.lang);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut out = String::from("# micasa settings\nversion=19\n");
        out.push_str(&format!("lang={}\n", match self.lang {
            crate::i18n::Lang::Zh => "zh",
            crate::i18n::Lang::En => "en",
        }));
        out.push_str(&format!("alpha_bg={}\n", match self.alpha_bg {
            AlphaBg::None => "none",
            AlphaBg::CheckerLight => "checker_light",
            AlphaBg::CheckerDark => "checker_dark",
            AlphaBg::Black => "black",
            AlphaBg::White => "white",
        }));
        out.push_str(&format!("image_anim={}\n", match self.image_anim {
            ImageAnim::System => "system",
            ImageAnim::On => "on",
            ImageAnim::Off => "off",
        }));
        let keys: Vec<&str> = FORMAT_GROUPS
            .iter()
            .enumerate()
            .filter(|(i, _)| self.formats[*i])
            .map(|(_, g)| g.key)
            .collect();
        out.push_str(&format!("formats={}\n", keys.join(",")));
        out.push_str(&format!("overlay_idle={}\n", match self.overlay_idle {
            OverlayIdle::S1 => "1",
            OverlayIdle::S2_5 => "2.5",
            OverlayIdle::S5 => "5",
            OverlayIdle::Never => "never",
        }));
        out.push_str(&format!("wheel={}\n", match self.wheel {
            WheelMode::Zoom => "zoom",
            WheelMode::Page => "page",
        }));
        out.push_str(&format!("wrap={}\n", if self.wrap { 1 } else { 0 }));
        out.push_str(&format!("nav_bar={}\n", if self.nav_bar { 1 } else { 0 }));
        out.push_str(&format!(
            "details_default={}\n",
            if self.details_default { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "start_fullscreen={}\n",
            if self.start_fullscreen { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "remember_window={}\n",
            if self.remember_window { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "always_on_top={}\n",
            if self.always_on_top { 1 } else { 0 }
        ));
        if self.remember_window {
            if let Some(w) = self.window_memory {
                out.push_str("window_saved=1\n");
                out.push_str(&format!("window_show={}\n", w.show));
                out.push_str(&format!("window_left={}\n", w.left));
                out.push_str(&format!("window_top={}\n", w.top));
                out.push_str(&format!("window_right={}\n", w.right));
                out.push_str(&format!("window_bottom={}\n", w.bottom));
            }
        }
        out.push_str(&format!("open_zoom={}\n", match self.open_zoom {
            OpenZoom::Smart => "smart",
            OpenZoom::Fit => "fit",
            OpenZoom::Actual => "actual",
        }));
        out.push_str(&format!("background={}\n", match self.background {
            BackgroundMode::Acrylic => "acrylic",
            BackgroundMode::Glass => "glass",
            BackgroundMode::ImageBlur => "image_blur",
            BackgroundMode::Solid => "solid",
        }));
        out.push_str(&format!("acrylic_color={}\n", self.acrylic_color.save_str()));
        out.push_str(&format!("acrylic_opacity={:.4}\n", self.acrylic_opacity));
        out.push_str(&format!("acrylic_noise={:.4}\n", self.acrylic_noise));
        out.push_str(&format!("acrylic_blur={:.4}\n", self.acrylic_blur));
        out.push_str(&format!("glass_color={}\n", self.glass_color.save_str()));
        out.push_str(&format!("glass_opacity={:.4}\n", self.glass_opacity));
        out.push_str(&format!("glass_blur={:.4}\n", self.glass_blur));
        out.push_str(&format!("image_blur={:.4}\n", self.image_blur));
        out.push_str(&format!("solid_color={}\n", self.solid_color.save_str()));
        out.push_str(&format!("solid_opacity={:.4}\n", self.solid_opacity));
        out.push_str(&format!("cache_auto={}\n", if self.cache_auto { 1 } else { 0 }));
        out.push_str(&format!("cache_trigger_ms={}\n", self.cache_trigger_ms));
        out.push_str(&format!("cache_ms_mp_progressive={:.4}\n", self.cache_ms_per_mp[0]));
        out.push_str(&format!("cache_ms_mp_tiff={:.4}\n", self.cache_ms_per_mp[1]));
        out.push_str(&format!("cache_ms_mp_png={:.4}\n", self.cache_ms_per_mp[2]));
        out.push_str(&format!("cache_ms_mp_other={:.4}\n", self.cache_ms_per_mp[3]));
        out.push_str(&format!("cache_samples_progressive={}\n", self.cache_samples[0]));
        out.push_str(&format!("cache_samples_tiff={}\n", self.cache_samples[1]));
        out.push_str(&format!("cache_samples_png={}\n", self.cache_samples[2]));
        out.push_str(&format!("cache_samples_other={}\n", self.cache_samples[3]));
        let tmp = path.with_file_name(format!(
            "{}.tmp{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("micasa.ini"),
            std::process::id()
        ));
        let result = std::fs::write(&tmp, &out).and_then(|_| std::fs::rename(&tmp, &path));
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            // 兜底直接写，避免临时文件问题导致完全丢设置
            if let Err(e2) = std::fs::write(&path, out) {
                crate::log::line(&format!("settings save failed: {e}; fallback {e2}"));
            }
        }
    }

    pub fn cache_policy(&self) -> crate::decode::CachePolicy {
        crate::decode::CachePolicy {
            enabled: self.cache_auto,
            trigger_ms: self.cache_trigger_ms,
            min_pixels: 8_000_000,
            max_pixels: 300_000_000,
            ms_per_mp: self.cache_ms_per_mp,
        }
    }

    /// 用实际 crop 耗时校准这台机器的每百万像素成本；钳制避免异常样本。
    pub fn observe_cache_sample(
        &mut self,
        class: crate::decode::CacheClass,
        elapsed_ms: u32,
        pixels: u64,
    ) -> bool {
        if pixels < 1_000_000 {
            return false;
        }
        let per_mp = (elapsed_ms as f32 / (pixels as f32 / 1_000_000.0)).clamp(0.05, 1000.0);
        let Some(v) = self.cache_ms_per_mp.get_mut(class.index()) else {
            return false;
        };
        let Some(count) = self.cache_samples.get_mut(class.index()) else {
            return false;
        };
        // 至少两个样本后才开始拒绝离群值；重任务/杀毒扫描的异常样本不污染基线。
        if *count >= 2 && (per_mp > *v * 3.0 || per_mp < *v / 3.0) {
            *count = count.saturating_add(1);
            return false;
        }
        let new = if *count == 0 {
            per_mp
        } else {
            *v * 0.72 + per_mp * 0.28
        };
        let rel = if *v > 0.0 {
            (new - *v).abs() / *v
        } else {
            1.0
        };
        let changed = *count == 0 || rel >= 0.12;
        if changed {
            *v = new;
        }
        *count = count.saturating_add(1);
        changed
    }

    /// 未知扩展名一律不放行；当前打开的文件由 files::siblings 单独兜底。
    pub fn allows_group(&self, key: &str) -> bool {
        FORMAT_GROUPS
            .iter()
            .position(|g| g.key == key)
            .map(|i| self.formats[i])
            .unwrap_or(false)
    }

    /// 缓存校验用：格式开关一变，文件夹列表缓存就失效。
    pub fn formats_mask(&self) -> u32 {
        let mut mask = 0u32;
        for (i, on) in self.formats.iter().enumerate() {
            if *on {
                mask |= 1 << i;
            }
        }
        mask
    }

    pub fn allows_ext(&self, ext: &str) -> bool {
        let ext = ext.to_ascii_lowercase();
        for (i, group) in FORMAT_GROUPS.iter().enumerate() {
            if group.exts.contains(&ext.as_str()) {
                return self.formats[i];
            }
        }
        false
    }
}

pub fn config_path() -> PathBuf {
    if let Some(custom) = std::env::var_os("MICASA_CONFIG") {
        return PathBuf::from(custom);
    }
    // 便携模式：exe 旁边有 micasa.ini 就优先用它
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let portable = dir.join("micasa.ini");
        if portable.exists() {
            return portable;
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("micasa").join("settings.ini")
}
