//! 极简 SVG 光栅化：path / rect / circle / ellipse / line / polyline / polygon，
//! 支持 viewBox、transform、fill/stroke、fill-rule、opacity，
//! 以及 <style> 里的简单 class/id/tag 选择器。
//!
//! 目标是看图标和简单矢量图，不是完整 SVG 实现：
//! 文本、渐变、滤镜、clipPath、mask、use、pattern 一律跳过。

use std::io::Read;
use std::path::Path;

use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory1, ID2D1RenderTarget, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_QUADRATIC_BEZIER_SEGMENT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    IWICBitmap, IWICImagingFactory, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad,
};

pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub disp_w: u32,
    pub disp_h: u32,
}

pub fn decode(path: &Path, max_side: u32, wic: &IWICImagingFactory) -> Result<Raster, String> {
    // 限制 SVG/SVGZ 大小与 gzip 输出，防止超大文件/压缩炸弹占满内存。
    const MAX_SVG_BYTES: u64 = 32 * 1024 * 1024;
    let meta = std::fs::metadata(path).map_err(|e| format!("读取失败: {e}"))?;
    if meta.len() > MAX_SVG_BYTES {
        return Err(format!("SVG 文件过大 ({:.1} MB)", meta.len() as f64 / 1048576.0));
    }
    let mut raw = Vec::with_capacity(meta.len().min(MAX_SVG_BYTES) as usize);
    std::fs::File::open(path)
        .map_err(|e| format!("读取失败: {e}"))?
        .take(MAX_SVG_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取失败: {e}"))?;
    if raw.len() as u64 > MAX_SVG_BYTES {
        return Err("SVG 文件过大".into());
    }
    let data = if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&raw[..])
            .take(MAX_SVG_BYTES + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("SVGZ 解压失败: {e}"))?;
        if out.len() as u64 > MAX_SVG_BYTES {
            return Err("SVGZ 解压后过大".into());
        }
        out
    } else {
        raw
    };
    let text = decode_text(&data);
    let doc = parse_xml(&text).map_err(|e| format!("XML 解析失败: {e}"))?;
    let svg = if doc.name == "svg" {
        &doc
    } else {
        return Err("根节点不是 <svg>".into());
    };

    let vb = svg.attr("viewBox").and_then(parse_viewbox);
    let w_attr = svg.attr("width").and_then(parse_len);
    let h_attr = svg.attr("height").and_then(parse_len);
    let (mut dw, mut dh) = match (w_attr, h_attr) {
        (Some(w), Some(h)) => (w, h),
        _ => match vb {
            Some((_, _, w, h)) => (w as f64, h as f64),
            None => (300.0, 150.0),
        },
    };
    if !dw.is_finite() || !dh.is_finite() || dw <= 0.0 || dh <= 0.0 {
        dw = 300.0;
        dh = 150.0;
    }
    let (vx, vy, vw, vh) = vb.unwrap_or((0.0, 0.0, dw as f32, dh as f32));
    if vw <= 0.0 || vh <= 0.0 {
        return Err("viewBox 无效".into());
    }

    // 位图按 viewport 的宽高比生成，长边不超过 4096，总像素不超过 12M
    let aspect = dw / dh;
    let long = max_side.clamp(256, 4096) as f64;
    let mut rw = if aspect >= 1.0 { long } else { long * aspect };
    let mut rh = if aspect >= 1.0 { long / aspect } else { long };
    if rw * rh > 12_000_000.0 {
        let k = (12_000_000.0 / (rw * rh)).sqrt();
        rw *= k;
        rh *= k;
    }
    let rw = (rw.round() as u32).max(1);
    let rh = (rh.round() as u32).max(1);

    // preserveAspectRatio 默认 xMidYMid meet
    let s = (rw as f32 / vw).min(rh as f32 / vh);
    let ox = (rw as f32 - vw * s) * 0.5;
    let oy = (rh as f32 - vh * s) * 0.5;
    let root = mul(
        mul(translate(-vx, -vy), scale(s, s)),
        translate(ox, oy),
    );

    let pixels = render(
        wic,
        rw,
        rh,
        root,
        &Style::default(),
        svg,
    )?;
    Ok(Raster {
        width: rw,
        height: rh,
        pixels,
        disp_w: dw.round().max(1.0) as u32,
        disp_h: dh.round().max(1.0) as u32,
    })
}

fn decode_text(data: &[u8]) -> String {
    if data.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = data[2..]
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u)
    } else if data.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = data[2..]
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        let body = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
        String::from_utf8_lossy(body).into_owned()
    }
}

// ---------------------------------------------------------------- XML

struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    /// 只对 <style> 有意义；XML 解析时把 CSS 文本存进来。
    text: String,
}

impl Node {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

fn parse_xml(src: &str) -> Result<Node, String> {
    let b = src.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;

    while i < b.len() {
        if b[i] != b'<' {
            let end = find(src, i, "<").unwrap_or(b.len());
            if let Some(top) = stack.last_mut() {
                if top.name.eq_ignore_ascii_case("style") {
                    top.text.push_str(&decode_entities(&src[i..end]));
                }
            }
            i = end;
            continue;
        }
        if src[i..].starts_with("<!--") {
            i = find(src, i + 4, "-->").map(|p| p + 3).unwrap_or(b.len());
            continue;
        }
        if src[i..].starts_with("<?") {
            i = find(src, i + 2, "?>").map(|p| p + 2).unwrap_or(b.len());
            continue;
        }
        if src[i..].starts_with("<![CDATA[") {
            match find(src, i + 9, "]]>") {
                Some(close) => {
                    if let Some(top) = stack.last_mut() {
                        if top.name.eq_ignore_ascii_case("style") {
                            top.text.push_str(&src[i + 9..close]);
                        }
                    }
                    i = close + 3;
                }
                None => i = b.len(),
            }
            continue;
        }
        if src[i..].starts_with("<!") {
            // DOCTYPE 可能带内部子集；先处理简单的 [ ... ] 情况
            let mut depth = 0i32;
            let mut j = i + 2;
            while j < b.len() {
                match b[j] {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    b'>' if depth <= 0 => break,
                    _ => {}
                }
                j += 1;
            }
            i = (j + 1).min(b.len());
            continue;
        }
        if src[i..].starts_with("</") {
            let end = find(src, i, ">").ok_or("标签未闭合")?;
            let name = src[i + 2..end].trim();
            i = end + 1;
            if let Some(node) = stack.pop() {
                if !node.name.eq_ignore_ascii_case(name) {
                    // 不严格匹配，按 XML 结构弹栈即可
                }
                attach(&mut stack, &mut root, node);
            }
            continue;
        }

        // 开始标签
        let mut j = i + 1;
        while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
            j += 1;
        }
        if j == i + 1 {
            i += 1;
            continue;
        }
        let name = src[i + 1..j].to_string();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_close = false;
        loop {
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= b.len() {
                break;
            }
            if b[j] == b'>' {
                j += 1;
                break;
            }
            if b[j] == b'/' {
                self_close = true;
                j += 1;
                continue;
            }
            let ks = j;
            while j < b.len()
                && !b[j].is_ascii_whitespace()
                && b[j] != b'='
                && b[j] != b'>'
                && b[j] != b'/'
            {
                j += 1;
            }
            let key = src[ks..j].to_string();
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut val = String::new();
            if j < b.len() && b[j] == b'=' {
                j += 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                    let q = b[j];
                    j += 1;
                    let vs = j;
                    while j < b.len() && b[j] != q {
                        j += 1;
                    }
                    val = decode_entities(&src[vs..j]);
                    if j < b.len() {
                        j += 1;
                    }
                } else {
                    let vs = j;
                    while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                        j += 1;
                    }
                    val = decode_entities(&src[vs..j]);
                }
            }
            if !key.is_empty() {
                attrs.push((key, val));
            }
        }
        i = j;
        let node = Node {
            name,
            attrs,
            children: Vec::new(),
            text: String::new(),
        };
        if self_close {
            attach(&mut stack, &mut root, node);
        } else {
            stack.push(node);
        }
    }

    while let Some(node) = stack.pop() {
        attach(&mut stack, &mut root, node);
    }
    root.ok_or_else(|| "没有找到元素".to_string())
}

fn attach(stack: &mut [Node], root: &mut Option<Node>, mut node: Node) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else if root.is_none() {
        // 跳过 XML 声明等非元素节点后，第一个元素就是根
        node.children.shrink_to_fit();
        *root = Some(node);
    }
}

fn find(s: &str, from: usize, pat: &str) -> Option<usize> {
    s.get(from..)?.find(pat).map(|p| p + from)
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        if b[i] != b'&' {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(end) = s[i..].find(';').map(|p| p + i) else {
            out.push('&');
            i += 1;
            continue;
        };
        let ent = &s[i + 1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => {
                ent[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(ch) = ch {
            out.push(ch);
            i = end + 1;
        } else {
            out.push('&');
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------- 属性解析

fn parse_len(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() || s.ends_with('%') {
        return None;
    }
    let mut num = s;
    let mut mul = 1.0;
    for (suffix, k) in [
        ("px", 1.0),
        ("pt", 96.0 / 72.0),
        ("pc", 16.0),
        ("mm", 96.0 / 25.4),
        ("cm", 96.0 / 2.54),
        ("in", 96.0),
    ] {
        if let Some(rest) = s.strip_suffix(suffix) {
            num = rest;
            mul = k;
            break;
        }
    }
    num.trim().parse::<f64>().ok().map(|v| v * mul)
}

fn parse_viewbox(s: &str) -> Option<(f32, f32, f32, f32)> {
    let v = parse_floats(s, 4)?;
    Some((v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32))
}

fn parse_numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        if b[i] == b'+' || b[i] == b'-' {
            i += 1;
        }
        let mut digits = false;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
                digits = true;
            }
        }
        if digits && i < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let save = i;
            i += 1;
            if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                i += 1;
            }
            let es = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i == es {
                i = save;
            }
        }
        if !digits {
            i += 1;
            continue;
        }
        if let Ok(v) = s[start..i].parse::<f64>() {
            out.push(v);
        }
    }
    out
}

fn parse_floats(s: &str, n: usize) -> Option<Vec<f64>> {
    let v = parse_numbers(s);
    if v.len() >= n {
        Some(v)
    } else {
        None
    }
}

// ---------------------------------------------------------------- 样式

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

#[derive(Clone)]
struct Style {
    fill: Option<Rgba>,
    stroke: Option<Rgba>,
    fill_alpha: f32,
    stroke_alpha: f32,
    stroke_width: f32,
    even_odd: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: Some(Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
            stroke: None,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            stroke_width: 1.0,
            even_odd: false,
        }
    }
}

impl Style {
    fn for_node(&self, node: &Node, css: &CssSheet) -> Self {
        let mut s = self.clone();
        for prop in [
            "fill",
            "stroke",
            "stroke-width",
            "fill-rule",
            "fill-opacity",
            "stroke-opacity",
            "opacity",
        ] {
            if let Some(v) = node.attr(prop) {
                apply_prop(&mut s, prop, v);
            }
        }
        // CSS 规则优先于表示属性，inline style 最后覆盖。
        css.apply(&mut s, node);
        if let Some(style) = node.attr("style") {
            for part in style.split(';') {
                if let Some((k, v)) = part.split_once(':') {
                    apply_prop(&mut s, k.trim(), v.trim());
                }
            }
        }
        s
    }
}

fn apply_prop(s: &mut Style, key: &str, value: &str) {
    match key {
        "fill" => s.fill = parse_color(value),
        "stroke" => s.stroke = parse_color(value),
        "stroke-width" => {
            if let Some(v) = parse_len(value) {
                s.stroke_width = v.max(0.0) as f32;
            }
        }
        "fill-rule" => s.even_odd = value.trim().eq_ignore_ascii_case("evenodd"),
        "fill-opacity" => {
            if let Ok(v) = value.trim().parse::<f32>() {
                s.fill_alpha = v.clamp(0.0, 1.0);
            }
        }
        "stroke-opacity" => {
            if let Ok(v) = value.trim().parse::<f32>() {
                s.stroke_alpha = v.clamp(0.0, 1.0);
            }
        }
        "opacity" => {
            if let Ok(v) = value.trim().parse::<f32>() {
                let v = v.clamp(0.0, 1.0);
                s.fill_alpha *= v;
                s.stroke_alpha *= v;
            }
        }
        _ => {}
    }
}

/// 极简 CSS：只处理 <style> 里的简单选择器和当前渲染器支持的属性。
/// 不支持伪类、属性选择器、@media、var() 和完整级联。
#[derive(Default)]
struct CssSheet {
    rules: Vec<CssRule>,
}

struct CssRule {
    selector: SimpleSelector,
    props: Vec<(String, String)>,
    specificity: (u8, u8, u8),
}

#[derive(Default)]
struct SimpleSelector {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    universal: bool,
}

impl SimpleSelector {
    /// 解析 `.cls`、`#id`、`path`、`path.cls`、`.a.b`、`*`。
    /// 带后代/子选择器的（`svg .cls`）取最后一个复合选择器，避免直接放弃整条规则。
    fn parse(src: &str) -> Option<Self> {
        let src = src.trim();
        if src.is_empty()
            || src.contains(':')
            || src.contains('[')
            || src.contains(']')
            || src.starts_with('@')
        {
            return None;
        }
        let last = src
            .split(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~'))
            .rfind(|part| !part.is_empty())?;
        let bytes = last.as_bytes();
        let mut i = 0;
        let mut tag = None;
        let mut id = None;
        let mut classes = Vec::new();
        let mut universal = false;

        if bytes.get(i) == Some(&b'*') {
            universal = true;
            i += 1;
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'#' {
                i += 1;
            }
            if i > start {
                tag = Some(last[start..i].to_ascii_lowercase());
            }
        }
        while i < bytes.len() {
            let kind = bytes[i];
            if kind != b'.' && kind != b'#' {
                return None;
            }
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'#' {
                i += 1;
            }
            if i == start {
                return None;
            }
            let name = &last[start..i];
            if kind == b'.' {
                classes.push(name.to_string());
            } else {
                if id.is_some() {
                    return None;
                }
                id = Some(name.to_string());
            }
        }
        if tag.is_none() && id.is_none() && classes.is_empty() && !universal {
            return None;
        }
        Some(Self {
            tag,
            id,
            classes,
            universal,
        })
    }

    fn matches(&self, node: &Node) -> bool {
        if !self.universal {
            if let Some(tag) = &self.tag {
                if !node.name.eq_ignore_ascii_case(tag) {
                    return false;
                }
            }
        }
        if let Some(id) = &self.id {
            if node.attr("id") != Some(id.as_str()) {
                return false;
            }
        }
        for class in &self.classes {
            let found = node
                .attr("class")
                .map(|v| v.split_whitespace().any(|c| c == class))
                .unwrap_or(false);
            if !found {
                return false;
            }
        }
        true
    }

    fn specificity(&self) -> (u8, u8, u8) {
        (
            self.id.is_some() as u8,
            self.classes.len().min(255) as u8,
            self.tag.is_some() as u8,
        )
    }
}

impl CssSheet {
    fn parse(text: &str) -> Self {
        let clean = strip_css_comments(text);
        let mut rules = Vec::new();
        let mut i = 0;
        while i < clean.len() {
            let Some(open_rel) = clean[i..].find('{') else {
                break;
            };
            let open = i + open_rel;
            let selector_text = clean[i..open].trim();
            let Some(close_rel) = clean[open + 1..].find('}') else {
                break;
            };
            let close = open + 1 + close_rel;
            if !selector_text.is_empty() && !selector_text.starts_with('@') {
                let props = parse_css_decls(&clean[open + 1..close]);
                if !props.is_empty() {
                    for selector in selector_text.split(',') {
                        if let Some(selector) = SimpleSelector::parse(selector) {
                            let specificity = selector.specificity();
                            rules.push(CssRule {
                                selector,
                                props: props.clone(),
                                specificity,
                            });
                        }
                    }
                }
            }
            i = close + 1;
        }
        // 低 specificity 先应用，高的后应用；同 specificity 保持源码顺序。
        rules.sort_by_key(|r| r.specificity);
        Self { rules }
    }

    fn apply(&self, style: &mut Style, node: &Node) {
        for rule in &self.rules {
            if rule.selector.matches(node) {
                for (key, value) in &rule.props {
                    apply_prop(style, key, value);
                }
            }
        }
    }
}

fn collect_style_text(node: &Node, out: &mut String) {
    if node.name.eq_ignore_ascii_case("style") {
        out.push_str(&node.text);
        out.push('\n');
    }
    for child in &node.children {
        collect_style_text(child, out);
    }
}

fn strip_css_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_css_decls(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for decl in body.split(';') {
        let Some((key, value)) = decl.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let mut value = value.trim();
        if value.to_ascii_lowercase().ends_with("!important") {
            value = value[..value.len() - "!important".len()].trim();
        }
        if !key.is_empty() && !value.is_empty() {
            out.push((key, value.to_string()));
        }
    }
    out
}

fn parse_color(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        return None;
    }
    // 渐变/变量暂不支持；按无填充处理，避免整块变黑。
    let head = s.get(..4).unwrap_or("");
    if head.eq_ignore_ascii_case("url(") || head.eq_ignore_ascii_case("var(") {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        let (r, g, b) = match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
                (r * 17, g * 17, b * 17)
            }
            6 => (
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            ),
            _ => return None,
        };
        return Some(Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        });
    }
    if let Some(rest) = s.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<&str> = rest.split(',').map(|p| p.trim()).collect();
        if parts.len() >= 3 {
            let v = |p: &str| -> Option<f32> {
                if let Some(pct) = p.strip_suffix('%') {
                    pct.parse::<f32>().ok().map(|v| (v / 100.0).clamp(0.0, 1.0))
                } else {
                    p.parse::<f32>().ok().map(|v| (v / 255.0).clamp(0.0, 1.0))
                }
            };
            return Some(Rgba {
                r: v(parts[0])?,
                g: v(parts[1])?,
                b: v(parts[2])?,
                a: 1.0,
            });
        }
        return None;
    }
    let (r, g, b) = match s.to_ascii_lowercase().as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "teal" => (0, 128, 128),
        "navy" => (0, 0, 128),
        "purple" => (128, 0, 128),
        "orange" => (255, 165, 0),
        "pink" => (255, 192, 203),
        "brown" => (165, 42, 42),
        "gold" => (255, 215, 0),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "lightgray" | "lightgrey" => (211, 211, 211),
        // currentColor 没有继承上下文，按黑色处理
        "currentcolor" => (0, 0, 0),
        _ => (0, 0, 0),
    };
    Some(Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    })
}

// ---------------------------------------------------------------- 矩阵

fn translate(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        m31: x,
        m32: y,
    }
}

fn scale(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        m11: x,
        m12: 0.0,
        m21: 0.0,
        m22: y,
        m31: 0.0,
        m32: 0.0,
    }
}

/// 行向量约定：apply(a, p) 后再 apply(b, p) == apply(mul(a, b), p)
fn mul(a: Matrix3x2, b: Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        m11: a.m11 * b.m11 + a.m12 * b.m21,
        m12: a.m11 * b.m12 + a.m12 * b.m22,
        m21: a.m21 * b.m11 + a.m22 * b.m21,
        m22: a.m21 * b.m12 + a.m22 * b.m22,
        m31: a.m31 * b.m11 + a.m32 * b.m21 + b.m31,
        m32: a.m31 * b.m12 + a.m32 * b.m22 + b.m32,
    }
}

fn parse_transform(s: &str) -> Matrix3x2 {
    let mut m = Matrix3x2::identity();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && !b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let ns = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let name = &s[ns..i];
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'(') {
            i += 1;
        }
        let as_ = i;
        while i < b.len() && b[i] != b')' {
            i += 1;
        }
        let args = parse_numbers(&s[as_..i]);
        if i < b.len() {
            i += 1;
        }
        let t = match name {
            "translate" => translate(
                args.first().copied().unwrap_or(0.0) as f32,
                args.get(1).copied().unwrap_or(0.0) as f32,
            ),
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0) as f32;
                let sy = args.get(1).copied().unwrap_or(sx as f64) as f32;
                scale(sx, sy)
            }
            "rotate" => {
                let a = args.first().copied().unwrap_or(0.0) as f32 * std::f32::consts::PI / 180.0;
                let (sn, cs) = a.sin_cos();
                let r = Matrix3x2 {
                    m11: cs,
                    m12: sn,
                    m21: -sn,
                    m22: cs,
                    m31: 0.0,
                    m32: 0.0,
                };
                if args.len() >= 3 {
                    let cx = args[1] as f32;
                    let cy = args[2] as f32;
                    mul(mul(translate(cx, cy), r), translate(-cx, -cy))
                } else {
                    r
                }
            }
            "matrix" if args.len() >= 6 => Matrix3x2 {
                m11: args[0] as f32,
                m12: args[1] as f32,
                m21: args[2] as f32,
                m22: args[3] as f32,
                m31: args[4] as f32,
                m32: args[5] as f32,
            },
            "skewX" => {
                let a = args.first().copied().unwrap_or(0.0) as f32 * std::f32::consts::PI / 180.0;
                Matrix3x2 {
                    m11: 1.0,
                    m12: 0.0,
                    m21: a.tan(),
                    m22: 1.0,
                    m31: 0.0,
                    m32: 0.0,
                }
            }
            "skewY" => {
                let a = args.first().copied().unwrap_or(0.0) as f32 * std::f32::consts::PI / 180.0;
                Matrix3x2 {
                    m11: 1.0,
                    m12: a.tan(),
                    m21: 0.0,
                    m22: 1.0,
                    m31: 0.0,
                    m32: 0.0,
                }
            }
            _ => Matrix3x2::identity(),
        };
        // SVG 的 transform 列表从右往左作用到点上；行向量矩阵要反过来乘
        m = mul(t, m);
    }
    m
}

// ---------------------------------------------------------------- 光栅化

fn render(
    wic: &IWICImagingFactory,
    width: u32,
    height: u32,
    root: Matrix3x2,
    style: &Style,
    svg: &Node,
) -> Result<Vec<u8>, String> {
    unsafe {
        let factory: ID2D1Factory1 =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).map_err(|e| e.to_string())?;
        let bitmap: IWICBitmap = wic
            .CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .map_err(|e| format!("创建位图失败: {e}"))?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = factory
            .CreateWicBitmapRenderTarget(&bitmap, &props)
            .map_err(|e| format!("创建渲染目标失败: {e}"))?;
        target.BeginDraw();
        let clear = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        target.Clear(Some(&clear));

        let mut css_text = String::new();
        collect_style_text(svg, &mut css_text);
        let css = CssSheet::parse(&css_text);
        let root_style = style.for_node(svg, &css);
        let base = mul(parse_transform(svg.attr("transform").unwrap_or("")), root);
        for child in &svg.children {
            draw_node(&factory, &target, child, &root_style, &css, base);
        }

        target
            .EndDraw(None, None)
            .map_err(|e| format!("绘制失败: {e}"))?;
        let stride = width * 4;
        let mut pixels = vec![0u8; (stride * height) as usize];
        bitmap
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .map_err(|e| format!("读取像素失败: {e}"))?;
        Ok(pixels)
    }
}

fn draw_node(
    factory: &ID2D1Factory1,
    target: &ID2D1RenderTarget,
    node: &Node,
    parent_style: &Style,
    css: &CssSheet,
    parent_matrix: Matrix3x2,
) {
    let name = node.name.as_str();
    if name == "defs"
        || name == "clipPath"
        || name == "mask"
        || name == "pattern"
        || name == "linearGradient"
        || name == "radialGradient"
        || name == "filter"
        || name == "style"
        || name == "title"
        || name == "desc"
        || name == "metadata"
        || name == "text"
        || name == "tspan"
        || name == "image"
        || name == "foreignObject"
        || name == "marker"
        || name == "symbol"
        || name == "use"
    {
        return;
    }
    if node
        .attr("display")
        .map(|v| v.trim() == "none")
        .unwrap_or(false)
        || node
            .attr("visibility")
            .map(|v| matches!(v.trim(), "hidden" | "collapse"))
            .unwrap_or(false)
    {
        return;
    }

    let style = parent_style.for_node(node, css);
    let m = mul(
        parse_transform(node.attr("transform").unwrap_or("")),
        parent_matrix,
    );

    let geo = match name {
        "svg" | "g" | "a" | "switch" => None,
        "path" => node.attr("d").and_then(|d| build_path(factory, d, style.even_odd)),
        "rect" => build_rect(factory, node, style.even_odd),
        "circle" => {
            let cx = num(node, "cx").unwrap_or(0.0);
            let cy = num(node, "cy").unwrap_or(0.0);
            let r = num(node, "r").unwrap_or(0.0).max(0.0);
            if r > 0.0 {
                build_ellipse(factory, cx, cy, r, r, style.even_odd)
            } else {
                None
            }
        }
        "ellipse" => {
            let cx = num(node, "cx").unwrap_or(0.0);
            let cy = num(node, "cy").unwrap_or(0.0);
            let rx = num(node, "rx").unwrap_or(0.0).max(0.0);
            let ry = num(node, "ry").unwrap_or(0.0).max(0.0);
            if rx > 0.0 && ry > 0.0 {
                build_ellipse(factory, cx, cy, rx, ry, style.even_odd)
            } else {
                None
            }
        }
        "line" => {
            let x1 = num(node, "x1").unwrap_or(0.0);
            let y1 = num(node, "y1").unwrap_or(0.0);
            let x2 = num(node, "x2").unwrap_or(0.0);
            let y2 = num(node, "y2").unwrap_or(0.0);
            build_poly(factory, &[(x1, y1), (x2, y2)], false, style.even_odd)
        }
        "polyline" | "polygon" => node.attr("points").and_then(|p| {
            let v = parse_numbers(p);
            if v.len() < 4 {
                return None;
            }
            let pts: Vec<(f32, f32)> = v
                .as_chunks::<2>().0.iter()
                .map(|p| (p[0] as f32, p[1] as f32))
                .collect();
            build_poly(factory, &pts, name == "polygon", style.even_odd)
        }),
        _ => None,
    };

    if let Some(geo) = geo {
        unsafe {
            target.SetTransform(&m);
            if let Some(fill) = style.fill {
                let color = D2D1_COLOR_F {
                    r: fill.r,
                    g: fill.g,
                    b: fill.b,
                    a: fill.a * style.fill_alpha,
                };
                if let Ok(brush) = target.CreateSolidColorBrush(&color, None) {
                    target.FillGeometry(&geo, &brush, None);
                }
            }
            if let Some(stroke) = style.stroke {
                let color = D2D1_COLOR_F {
                    r: stroke.r,
                    g: stroke.g,
                    b: stroke.b,
                    a: stroke.a * style.stroke_alpha,
                };
                if let Ok(brush) = target.CreateSolidColorBrush(&color, None) {
                    if style.stroke_width > 0.0 {
                        target.DrawGeometry(&geo, &brush, style.stroke_width, None);
                    }
                }
            }
            target.SetTransform(&Matrix3x2::identity());
        }
    }

    for child in &node.children {
        draw_node(factory, target, child, &style, css, m);
    }
}

fn num(node: &Node, key: &str) -> Option<f32> {
    node.attr(key).and_then(parse_len).map(|v| v as f32)
}

fn build_poly(
    factory: &ID2D1Factory1,
    pts: &[(f32, f32)],
    closed: bool,
    even_odd: bool,
) -> Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1> {
    if pts.len() < 2 {
        return None;
    }
    unsafe {
        let geo = factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        sink.SetFillMode(if even_odd {
            D2D1_FILL_MODE_ALTERNATE
        } else {
            D2D1_FILL_MODE_WINDING
        });
        sink.BeginFigure(
            Vector2 {
                x: pts[0].0,
                y: pts[0].1,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        for p in &pts[1..] {
            sink.AddLine(Vector2 { x: p.0, y: p.1 });
        }
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close().ok()?;
        Some(geo)
    }
}

fn build_rect(
    factory: &ID2D1Factory1,
    node: &Node,
    even_odd: bool,
) -> Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1> {
    let x = num(node, "x").unwrap_or(0.0);
    let y = num(node, "y").unwrap_or(0.0);
    let w = num(node, "width").unwrap_or(0.0);
    let h = num(node, "height").unwrap_or(0.0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let mut rx = num(node, "rx").unwrap_or(0.0).max(0.0);
    let mut ry = num(node, "ry").unwrap_or(0.0).max(0.0);
    if rx == 0.0 && ry > 0.0 {
        rx = ry;
    }
    if ry == 0.0 && rx > 0.0 {
        ry = rx;
    }
    rx = rx.min(w * 0.5);
    ry = ry.min(h * 0.5);
    unsafe {
        let geo = factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        sink.SetFillMode(if even_odd {
            D2D1_FILL_MODE_ALTERNATE
        } else {
            D2D1_FILL_MODE_WINDING
        });
        let p = |x: f32, y: f32| Vector2 { x, y };
        sink.BeginFigure(p(x + rx, y), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(p(x + w - rx, y));
        if rx > 0.0 {
            arc_beziers(&sink, x + w - rx, y, rx, ry, 0.0, false, true, x + w, y + ry);
            sink.AddLine(p(x + w, y + h - ry));
            arc_beziers(&sink, x + w, y + h - ry, rx, ry, 0.0, false, true, x + w - rx, y + h);
            sink.AddLine(p(x + rx, y + h));
            arc_beziers(&sink, x + rx, y + h, rx, ry, 0.0, false, true, x, y + h - ry);
            sink.AddLine(p(x, y + ry));
            arc_beziers(&sink, x, y + ry, rx, ry, 0.0, false, true, x + rx, y);
        } else {
            sink.AddLine(p(x + w, y));
            sink.AddLine(p(x + w, y + h));
            sink.AddLine(p(x, y + h));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close().ok()?;
        Some(geo)
    }
}

fn build_ellipse(
    factory: &ID2D1Factory1,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    even_odd: bool,
) -> Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1> {
    unsafe {
        let geo = factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        sink.SetFillMode(if even_odd {
            D2D1_FILL_MODE_ALTERNATE
        } else {
            D2D1_FILL_MODE_WINDING
        });
        sink.BeginFigure(
            Vector2 {
                x: cx + rx,
                y: cy,
            },
            D2D1_FIGURE_BEGIN_FILLED,
        );
        arc_beziers(&sink, cx + rx, cy, rx, ry, 0.0, false, true, cx, cy + ry);
        arc_beziers(&sink, cx, cy + ry, rx, ry, 0.0, false, true, cx - rx, cy);
        arc_beziers(&sink, cx - rx, cy, rx, ry, 0.0, false, true, cx, cy - ry);
        arc_beziers(&sink, cx, cy - ry, rx, ry, 0.0, false, true, cx + rx, cy);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close().ok()?;
        Some(geo)
    }
}

/// 把 SVG 的椭圆弧按规范转成三次贝塞尔。Direct2D 的 AddArc 方向和
/// SVG sweep-flag 的对应关系不可靠，直接自己算控制点。
#[allow(clippy::too_many_arguments)] // 椭圆弧本身就是 10 个标量，打包结构体反而更难读
fn arc_beziers(
    sink: &windows::Win32::Graphics::Direct2D::ID2D1GeometrySink,
    x1: f32,
    y1: f32,
    mut rx: f32,
    mut ry: f32,
    phi_deg: f32,
    large: bool,
    sweep: bool,
    x2: f32,
    y2: f32,
) {
    let pi = std::f32::consts::PI;
    let phi = phi_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx = (x1 - x2) * 0.5;
    let dy = (y1 - y2) * 0.5;
    let x1p = cos_phi * dx + sin_phi * dy;
    let y1p = -sin_phi * dx + cos_phi * dy;

    let mut rx2 = rx * rx;
    let mut ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let lambda = x1p2 / rx2 + y1p2 / ry2;
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
        rx2 = rx * rx;
        ry2 = ry * ry;
    }
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = rx2 * y1p2 + ry2 * x1p2;
    let coef = if den <= 1e-12 { 0.0 } else { (num / den).sqrt() };
    let sign = if large != sweep { 1.0 } else { -1.0 };
    let cxp = sign * coef * (rx * y1p / ry);
    let cyp = sign * coef * (-ry * x1p / rx);
    let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) * 0.5;

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let t1 = uy.atan2(ux);
    let mut dt = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    if !sweep && dt > 0.0 {
        dt -= 2.0 * pi;
    }
    if sweep && dt < 0.0 {
        dt += 2.0 * pi;
    }
    let segs = (dt.abs() / (pi * 0.5)).ceil().max(1.0);
    let step = dt / segs;
    let map = |px: f32, py: f32| Vector2 {
        x: cx + cos_phi * rx * px - sin_phi * ry * py,
        y: cy + sin_phi * rx * px + cos_phi * ry * py,
    };
    for k in 0..segs as usize {
        let a0 = t1 + step * k as f32;
        let a1 = a0 + step;
        let alpha = (4.0 / 3.0) * (step / 4.0).tan();
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let seg = D2D1_BEZIER_SEGMENT {
            point1: map(c0 - alpha * s0, s0 + alpha * c0),
            point2: map(c1 + alpha * s1, s1 - alpha * c1),
            point3: map(c1, s1),
        };
        unsafe {
            sink.AddBezier(&seg);
        }
    }
}

fn build_path(
    factory: &ID2D1Factory1,
    d: &str,
    even_odd: bool,
) -> Option<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry1> {
    let mut p = PathParser::new(d);
    unsafe {
        let geo = factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        sink.SetFillMode(if even_odd {
            D2D1_FILL_MODE_ALTERNATE
        } else {
            D2D1_FILL_MODE_WINDING
        });
        if !p.run(&sink) {
            let _ = sink.Close();
            return None;
        }
        sink.Close().ok()?;
        Some(geo)
    }
}

struct PathParser<'a> {
    b: &'a [u8],
    i: usize,
    cmd: u8,
    cur: (f32, f32),
    start: (f32, f32),
    prev_ctrl: Option<(f32, f32)>,
    figure: bool,
}

impl<'a> PathParser<'a> {
    fn new(d: &'a str) -> Self {
        Self {
            b: d.as_bytes(),
            i: 0,
            cmd: 0,
            cur: (0.0, 0.0),
            start: (0.0, 0.0),
            prev_ctrl: None,
            figure: false,
        }
    }

    fn ws(&mut self) {
        while self.i < self.b.len()
            && (self.b[self.i].is_ascii_whitespace() || self.b[self.i] == b',')
        {
            self.i += 1;
        }
    }

    fn num(&mut self) -> Option<f32> {
        self.ws();
        let s = self.i;
        if self.i < self.b.len() && (self.b[self.i] == b'+' || self.b[self.i] == b'-') {
            self.i += 1;
        }
        let mut digits = false;
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
            digits = true;
        }
        if self.i < self.b.len() && self.b[self.i] == b'.' {
            self.i += 1;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
                digits = true;
            }
        }
        if digits && self.i < self.b.len() && (self.b[self.i] == b'e' || self.b[self.i] == b'E') {
            let save = self.i;
            self.i += 1;
            if self.i < self.b.len() && (self.b[self.i] == b'+' || self.b[self.i] == b'-') {
                self.i += 1;
            }
            let es = self.i;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == es {
                self.i = save;
            }
        }
        let text = std::str::from_utf8(&self.b[s..self.i]).ok()?;
        text.parse::<f32>().ok()
    }

    fn pair(&mut self) -> Option<(f32, f32)> {
        let x = self.num()?;
        let y = self.num()?;
        Some((x, y))
    }

    fn flag(&mut self) -> Option<bool> {
        self.ws();
        match self.b.get(self.i) {
            Some(b'0') => {
                self.i += 1;
                Some(false)
            }
            Some(b'1') => {
                self.i += 1;
                Some(true)
            }
            _ => None,
        }
    }

    fn begin(&mut self, sink: &windows::Win32::Graphics::Direct2D::ID2D1GeometrySink) {
        if !self.figure {
            unsafe {
                sink.BeginFigure(
                    Vector2 {
                        x: self.cur.0,
                        y: self.cur.1,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
            }
            self.figure = true;
        }
    }

    fn line_to(
        &mut self,
        sink: &windows::Win32::Graphics::Direct2D::ID2D1GeometrySink,
        x: f32,
        y: f32,
    ) {
        self.begin(sink);
        unsafe {
            sink.AddLine(Vector2 { x, y });
        }
        self.cur = (x, y);
        self.prev_ctrl = None;
    }

    fn run(&mut self, sink: &windows::Win32::Graphics::Direct2D::ID2D1GeometrySink) -> bool {
        while self.i < self.b.len() {
            self.ws();
            if self.i >= self.b.len() {
                break;
            }
            if self.b[self.i].is_ascii_alphabetic() {
                self.cmd = self.b[self.i];
                self.i += 1;
            } else if self.cmd == 0 {
                return false;
            }
            let rel = self.cmd.is_ascii_lowercase();
            let base = self.cmd.to_ascii_uppercase();
            match base {
                b'Z' => {
                    if self.figure {
                        unsafe {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        self.figure = false;
                    }
                    self.cur = self.start;
                    self.prev_ctrl = None;
                    // Z 后面没有命令就直接结束，避免数字跟着 Z 死循环
                    self.cmd = 0;
                    continue;
                }
                b'M' => {
                    let Some((mut x, mut y)) = self.pair() else {
                        return false;
                    };
                    if rel {
                        x += self.cur.0;
                        y += self.cur.1;
                    }
                    if self.figure {
                        unsafe {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        self.figure = false;
                    }
                    self.cur = (x, y);
                    self.start = (x, y);
                    self.begin(sink);
                    self.prev_ctrl = None;
                    // 后续坐标对按 L/l 处理
                    self.cmd = if rel { b'l' } else { b'L' };
                }
                b'L' => {
                    let Some((mut x, mut y)) = self.pair() else {
                        return false;
                    };
                    if rel {
                        x += self.cur.0;
                        y += self.cur.1;
                    }
                    self.line_to(sink, x, y);
                }
                b'H' => {
                    let Some(x) = self.num() else {
                        return false;
                    };
                    let x = if rel { x + self.cur.0 } else { x };
                    self.line_to(sink, x, self.cur.1);
                }
                b'V' => {
                    let Some(y) = self.num() else {
                        return false;
                    };
                    let y = if rel { y + self.cur.1 } else { y };
                    self.line_to(sink, self.cur.0, y);
                }
                b'C' | b'S' => {
                    let (c1, c2, end) = if base == b'C' {
                        let Some((mut c1x, mut c1y)) = self.pair() else {
                            return false;
                        };
                        let Some((mut c2x, mut c2y)) = self.pair() else {
                            return false;
                        };
                        let Some((mut x, mut y)) = self.pair() else {
                            return false;
                        };
                        if rel {
                            c1x += self.cur.0;
                            c1y += self.cur.1;
                            c2x += self.cur.0;
                            c2y += self.cur.1;
                            x += self.cur.0;
                            y += self.cur.1;
                        }
                        ((c1x, c1y), (c2x, c2y), (x, y))
                    } else {
                        let c1 = self.prev_ctrl.unwrap_or(self.cur);
                        let Some((mut c2x, mut c2y)) = self.pair() else {
                            return false;
                        };
                        let Some((mut x, mut y)) = self.pair() else {
                            return false;
                        };
                        if rel {
                            c2x += self.cur.0;
                            c2y += self.cur.1;
                            x += self.cur.0;
                            y += self.cur.1;
                        }
                        (c1, (c2x, c2y), (x, y))
                    };
                    self.begin(sink);
                    let seg = D2D1_BEZIER_SEGMENT {
                        point1: Vector2 {
                            x: c1.0,
                            y: c1.1,
                        },
                        point2: Vector2 {
                            x: c2.0,
                            y: c2.1,
                        },
                        point3: Vector2 {
                            x: end.0,
                            y: end.1,
                        },
                    };
                    unsafe {
                        sink.AddBezier(&seg);
                    }
                    self.cur = end;
                    self.prev_ctrl = Some(c2);
                }
                b'Q' | b'T' => {
                    let (c, end) = if base == b'Q' {
                        let Some((mut cx, mut cy)) = self.pair() else {
                            return false;
                        };
                        let Some((mut x, mut y)) = self.pair() else {
                            return false;
                        };
                        if rel {
                            cx += self.cur.0;
                            cy += self.cur.1;
                            x += self.cur.0;
                            y += self.cur.1;
                        }
                        ((cx, cy), (x, y))
                    } else {
                        let c = self
                            .prev_ctrl
                            .map(|p| (2.0 * self.cur.0 - p.0, 2.0 * self.cur.1 - p.1))
                            .unwrap_or(self.cur);
                        let Some((mut x, mut y)) = self.pair() else {
                            return false;
                        };
                        if rel {
                            x += self.cur.0;
                            y += self.cur.1;
                        }
                        (c, (x, y))
                    };
                    self.begin(sink);
                    let seg = D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: Vector2 {
                            x: c.0,
                            y: c.1,
                        },
                        point2: Vector2 {
                            x: end.0,
                            y: end.1,
                        },
                    };
                    unsafe {
                        sink.AddQuadraticBezier(&seg);
                    }
                    self.cur = end;
                    self.prev_ctrl = Some(c);
                }
                b'A' => {
                    let Some(rx) = self.num() else { return false };
                    let Some(ry) = self.num() else { return false };
                    let Some(rot) = self.num() else { return false };
                    let Some(large) = self.flag() else {
                        return false;
                    };
                    let Some(sweep) = self.flag() else {
                        return false;
                    };
                    let Some((mut x, mut y)) = self.pair() else {
                        return false;
                    };
                    if rel {
                        x += self.cur.0;
                        y += self.cur.1;
                    }
                    if rx.abs() < 1e-6 || ry.abs() < 1e-6 {
                        self.line_to(sink, x, y);
                        continue;
                    }
                    self.begin(sink);
                    arc_beziers(
                        sink,
                        self.cur.0,
                        self.cur.1,
                        rx,
                        ry,
                        rot,
                        large,
                        sweep,
                        x,
                        y,
                    );
                    self.cur = (x, y);
                    self.prev_ctrl = None;
                }
                _ => return false,
            }
        }
        if self.figure {
            unsafe {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
        }
        true
    }
}
