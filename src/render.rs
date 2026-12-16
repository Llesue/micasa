//! D3D11 + DXGI + Direct2D + DirectWrite 的最小渲染器。
//!
//! 只做三件事：画一张位图、画矩形/圆角矩形/线、画文字。
//! 不追求通用，够这个程序用就行。

use windows::core::{Interface, Result};
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext, D2D1_EXTEND_MODE_CLAMP, D2D1_EXTEND_MODE_WRAP,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, ID2D1Factory1, ID2D1SolidColorBrush,
    D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
    D2D1_COLOR_SPACE_SRGB, D2D1_BITMAP_BRUSH_PROPERTIES1,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    ID2D1BitmapBrush1, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1_PROPERTY_TYPE_MATRIX_5X4, ID2D1Effect, CLSID_D2D1ColorMatrix,
    D2D1_ELLIPSE, D2D1_LAYER_OPTIONS1, D2D1_LAYER_PARAMETERS1,
    ID2D1Geometry, ID2D1Layer, ID2D1LinearGradientBrush,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11_BUFFER_DESC, D3D11_SUBRESOURCE_DATA,
    D3D11_SAMPLER_DESC, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_TEXTURE_ADDRESS_WRAP, D3D11_COMPARISON_NEVER, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_IMMUTABLE, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE,
    D3D11_VIEWPORT, ID3D11Buffer, ID3D11PixelShader, ID3D11VertexShader,
    ID3D11SamplerState, ID3D11ShaderResourceView,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter3, IDXGIDevice, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
    DXGI_QUERY_VIDEO_MEMORY_INFO, DXGI_PRESENT, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Imaging::{
    IWICImagingFactory, CLSID_WICImagingFactory, GUID_ContainerFormatPng,
    GUID_WICPixelFormat32bppBGRA, WICBitmapEncoderNoCache,
};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};


struct PanoState {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    cb: ID3D11Buffer,
    srv: Option<ID3D11ShaderResourceView>,
    _tex: Option<ID3D11Texture2D>,
}

#[derive(Clone, Copy)]
pub struct Color(pub f32, pub f32, pub f32, pub f32);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
    }
    const fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0, g: self.1, b: self.2, a: self.3 }
    }
}


enum Presenter {
    Legacy {
        _dcomp: IDCompositionDevice,
        _target: IDCompositionTarget,
        _visual: IDCompositionVisual,
    },
    Wuc(crate::wuc::WucPresenter),
}

struct OffscreenState {
    prev_d2d: ID2D1DeviceContext,
    prev_brushes: Vec<(D2D1_COLOR_F, ID2D1SolidColorBrush, u64)>,
    prev_vgrad: Option<(f32, f32, f32, f32, D2D1_COLOR_F, D2D1_COLOR_F, ID2D1LinearGradientBrush)>,
    prev_tick: u64,
    bmp: windows::Win32::Graphics::Direct2D::ID2D1Bitmap1,
}

pub struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    d2d: ID2D1DeviceContext,
    d2d_device: ID2D1Device,
    d2d_factory: ID2D1Factory1,
    dwrite: IDWriteFactory,
    icon_format: IDWriteTextFormat,
    brushes: Vec<(D2D1_COLOR_F, ID2D1SolidColorBrush, u64)>,
    brush_tick: u64,
    text_layouts: Vec<(String, u32, u32, u32, u8, IDWriteTextLayout, u64)>,
    icon_layouts: Vec<(char, u32, u32, IDWriteTextLayout, u64)>,
    text_formats: Vec<((u32, u8), IDWriteTextFormat)>,
    layout_tick: u64,
    bitmap_pool: Vec<(u32, u32, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1)>,
    bitmap_pool_bytes: usize,
    adapter3: Option<IDXGIAdapter3>,
    offscreen: Option<OffscreenState>,
    vgrad: Option<(f32, f32, f32, f32, D2D1_COLOR_F, D2D1_COLOR_F, ID2D1LinearGradientBrush)>,
    wic: IWICImagingFactory,
    presenter: Presenter,
    width: u32,
    height: u32,
    checker_light: Option<ID2D1BitmapBrush1>,
    checker_dark: Option<ID2D1BitmapBrush1>,
    noise_brush: Option<ID2D1BitmapBrush1>,
    invert_effect: Option<ID2D1Effect>,
    pano: Option<PanoState>,
    layer: Option<ID2D1Layer>,
    pub snapshot: Option<String>,
}

#[derive(Clone)]
pub struct Bitmap(pub windows::Win32::Graphics::Direct2D::ID2D1Bitmap1);

impl Renderer {
    pub fn new(hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        Self::new_impl(hwnd, width, height, true)
    }

    /// 不启用 WUC 的轻量渲染器，用于独立的设置窗口（避免重复创建 DispatcherQueue / backdrop）。
    pub fn new_legacy(hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        Self::new_impl(hwnd, width, height, false)
    }

    /// 独立设置窗口复用主窗口的 D3D11/D2D 设备与 DXGI factory，避免再创建一套 GPU 设备。
    pub fn new_legacy_shared(
        hwnd: HWND,
        width: u32,
        height: u32,
        parent: &Renderer,
    ) -> Result<Self> {
        unsafe {
            let device = parent.device.clone();
            let context = parent.context.clone();
            let dxgi_device: IDXGIDevice = device.cast()?;
            let adapter = dxgi_device.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap = factory.CreateSwapChainForComposition(&device, &desc, None)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            dcomp.Commit()?;
            let presenter = Presenter::Legacy {
                _dcomp: dcomp,
                _target: target,
                _visual: visual,
            };
            let d2d_factory = parent.d2d_factory.clone();
            let d2d_device = parent.d2d_device.clone();
            let d2d = d2d_device.CreateDeviceContext(Default::default())?;
            d2d.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dwrite = parent.dwrite.clone();
            let icon_format = make_icon_format(&dwrite)?;
            let wic = parent.wic.clone();
            let invert_effect = d2d.CreateEffect(&CLSID_D2D1ColorMatrix).ok();
            Ok(Self {
                device,
                context,
                swap,
                d2d,
                d2d_device,
                d2d_factory,
                dwrite,
                icon_format,
                brushes: Vec::new(),
                brush_tick: 0,
                text_layouts: Vec::new(),
                icon_layouts: Vec::new(),
                text_formats: Vec::new(),
                layout_tick: 0,
                bitmap_pool: Vec::new(),
                bitmap_pool_bytes: 0,
                adapter3: adapter.cast::<IDXGIAdapter3>().ok(),
                offscreen: None,
                vgrad: None,
                wic,
                presenter,
                width,
                height,
                checker_light: None,
                checker_dark: None,
                noise_brush: None,
                invert_effect,
                pano: None,
                layer: None,
                snapshot: None,
            })
        }
    }

    fn new_impl(hwnd: HWND, width: u32, height: u32, allow_wuc: bool) -> Result<Self> {
        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            crate::log::line("d3d11 device ok");
            let device = device.unwrap();
            let context = context.unwrap();

            let dxgi_device: IDXGIDevice = windows::core::Interface::cast(&device)?;
            let adapter = dxgi_device.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;

            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap = factory
                .CreateSwapChainForComposition(&device, &desc, None)
                .map_err(|e| {
                    crate::log::line(&format!("swapchain FAIL {e}"));
                    e
                })?;
            crate::log::line("swapchain ok");

            // Win11 22H2+ 默认走 WUC 实时 backdrop；可用 MICASA_WUC=0 强制回退旧 DWM 路径做对比。
            // Win10 的经典 WCA 亚克力不经过 WUC presenter。
            let wuc_enabled = allow_wuc
                && crate::window::wuc_supported()
                && std::env::var("MICASA_WUC").map(|v| v != "0").unwrap_or(true);
            let wuc = if wuc_enabled {
                match crate::wuc::WucPresenter::new(hwnd, &swap, width, height) {
                    Ok(p) => {
                        crate::log::line("wuc ok");
                        Some(p)
                    }
                    Err(e) => {
                        crate::log::line(&format!("wuc FAIL {e}"));
                        None
                    }
                }
            } else {
                None
            };
            let presenter = if let Some(p) = wuc {
                Presenter::Wuc(p)
            } else {
                let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
                let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
                let visual = dcomp.CreateVisual()?;
                visual.SetContent(&swap)?;
                target.SetRoot(&visual)?;
                dcomp.Commit()?;
                crate::log::line("dcomp ok");
                Presenter::Legacy {
                    _dcomp: dcomp,
                    _target: target,
                    _visual: visual,
                }
            };

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let d2d = d2d_device.CreateDeviceContext(Default::default())?;
            crate::log::line("d2d ok");
            d2d.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let icon_format = make_icon_format(&dwrite)?;

            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let invert_effect = d2d.CreateEffect(&CLSID_D2D1ColorMatrix).ok();
            crate::log::line("wic ok");

            Ok(Self {
                device,
                context,
                swap,
                d2d,
                d2d_device,
                d2d_factory,
                dwrite,
                icon_format,
                brushes: Vec::new(),
                brush_tick: 0,
                text_layouts: Vec::new(),
                icon_layouts: Vec::new(),
                text_formats: Vec::new(),
                layout_tick: 0,
                bitmap_pool: Vec::new(),
                bitmap_pool_bytes: 0,
                adapter3: adapter.cast::<IDXGIAdapter3>().ok(),
                offscreen: None,
                vgrad: None,
                wic,
                presenter,
                width,
                height,
                checker_light: None,
                checker_dark: None,
                noise_brush: None,
                invert_effect,
                pano: None,
                layer: None,
                snapshot: None,
            })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn wuc_active(&self) -> bool {
        matches!(self.presenter, Presenter::Wuc(_))
    }

    /// 查询本地显存预算/当前用量（DXGI 1.4+）。失败返回 None。
    pub fn gpu_memory_info(&self) -> Option<(u64, u64)> {
        let a = self.adapter3.as_ref()?;
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        unsafe {
            a.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                .ok()?;
        }
        Some((info.CurrentUsage, info.Budget))
    }

    /// 回收纹理池与文本布局缓存（最小化/低内存/语言切换时）。
    pub fn trim_caches(&mut self) {
        self.bitmap_pool.clear();
        self.bitmap_pool_bytes = 0;
        self.clear_text_cache();
    }

    pub fn clear_text_cache(&mut self) {
        self.text_layouts.clear();
        self.icon_layouts.clear();
        self.text_formats.clear();
    }

    pub fn recycle_bitmap(&mut self, width: u32, height: u32, bmp: Bitmap) {
        let bytes = width as usize * height as usize * 4;
        const MAX_POOL_BYTES: usize = 64 * 1024 * 1024;
        if self.bitmap_pool_bytes + bytes > MAX_POOL_BYTES {
            return;
        }
        self.bitmap_pool.push((width, height, bmp.0));
        self.bitmap_pool_bytes += bytes;
    }

    pub fn set_wuc_backdrop(&mut self, enabled: bool) {
        if let Presenter::Wuc(p) = &self.presenter {
            p.set_backdrop_enabled(enabled);
        }
    }

    pub fn set_wuc_blur(&mut self, std_dev: f32) {
        if let Presenter::Wuc(p) = &mut self.presenter {
            p.set_blur(std_dev);
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 || (width == self.width && height == self.height) {
            return Ok(());
        }
        unsafe {
            self.d2d.SetTarget(None);
            self.swap.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        if let Presenter::Wuc(p) = &self.presenter {
            p.resize(width, height);
        }
        self.width = width;
        self.height = height;
        Ok(())
    }

    /// 开始把后续绘制录到离屏 D2D 位图（静态详情面板缓存）。
    /// offset_x 会加到绘制坐标上（面板从屏幕 x=px 处开始）。
    pub fn begin_offscreen(&mut self, width: u32, height: u32, offset_x: f32) -> bool {
        if self.offscreen.is_some() || width == 0 || height == 0 {
            return false;
        }
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                ..Default::default()
            };
            let Ok(dc) = self.d2d_device.CreateDeviceContext(Default::default()) else {
                return false;
            };
            let Ok(bmp) = dc.CreateBitmap(
                D2D_SIZE_U { width, height },
                None,
                0,
                &props,
            ) else {
                return false;
            };
            dc.SetTarget(&bmp);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.BeginDraw();
            let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
            dc.Clear(Some(&clear));
            dc.SetTransform(&Matrix3x2::translation(offset_x, 0.0));
            let prev_d2d = std::mem::replace(&mut self.d2d, dc);
            let prev_brushes = std::mem::take(&mut self.brushes);
            let prev_vgrad = self.vgrad.take();
            let prev_tick = self.brush_tick;
            self.brush_tick = 0;
            self.offscreen = Some(OffscreenState {
                prev_d2d,
                prev_brushes,
                prev_vgrad,
                prev_tick,
                bmp: bmp.clone(),
            });
            true
        }
    }

    pub fn end_offscreen(&mut self) -> Option<Bitmap> {
        let st = self.offscreen.take()?;
        unsafe {
            let _ = self.d2d.EndDraw(None, None);
        }
        self.d2d = st.prev_d2d;
        self.brushes = st.prev_brushes;
        self.vgrad = st.prev_vgrad;
        self.brush_tick = st.prev_tick;
        Some(Bitmap(st.bmp))
    }

    pub fn begin(&mut self) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target = self.d2d.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.d2d.SetTarget(&target);
            self.d2d.BeginDraw();
            let clear = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
            self.d2d.Clear(Some(&clear));
            let ident = Matrix3x2::identity();
            self.d2d.SetTransform(&ident);
        }
        Ok(())
    }

    pub fn end(&mut self) -> Result<()> {
        unsafe {
            self.d2d.EndDraw(None, None)?;
            if let Some(path) = self.snapshot.take() {
                if let Err(e) = self.save_png(&path) {
                    crate::log::line(&format!("snapshot FAIL {e}"));
                } else {
                    crate::log::line(&format!("snapshot ok {path}"));
                }
            }
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
            if let Presenter::Legacy { _dcomp, .. } = &self.presenter {
                let _ = _dcomp.Commit();
            }
        }
        Ok(())
    }

    fn save_png(&mut self, path: &str) -> Result<()> {
        unsafe {
            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            back.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.unwrap();
            self.context.CopyResource(&staging, &back);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;

            let w = desc.Width;
            let h = desc.Height;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let src = mapped.pData as *const u8;
            for y in 0..h as usize {
                std::ptr::copy_nonoverlapping(
                    src.add(y * mapped.RowPitch as usize),
                    buf.as_mut_ptr().add(y * w as usize * 4),
                    w as usize * 4,
                );
            }
            self.context.Unmap(&staging, 0);

            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromFilename(
                windows::core::PCWSTR(wide.as_ptr()),
                GENERIC_WRITE.0,
            )?;
            let encoder = self
                .wic
                .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.unwrap();
            frame.Initialize(None)?;
            frame.SetSize(w, h)?;
            let mut fmt = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut fmt)?;
            frame.WritePixels(h, w * 4, &buf)?;
            frame.Commit()?;
            encoder.Commit()?;
        }
        Ok(())
    }

    fn brush(&mut self, color: Color) -> Result<ID2D1SolidColorBrush> {
        let c = color.d2d();
        self.brush_tick = self.brush_tick.wrapping_add(1);
        if let Some((_, b, used)) = self
            .brushes
            .iter_mut()
            .find(|(k, _, _)| k.r == c.r && k.g == c.g && k.b == c.b && k.a == c.a)
        {
            *used = self.brush_tick;
            return Ok(b.clone());
        }
        unsafe {
            let b = self.d2d.CreateSolidColorBrush(&c, None)?;
            // 固定容量 LRU，避免连续 alpha 动画永久累积画刷。
            const MAX_BRUSHES: usize = 96;
            if self.brushes.len() >= MAX_BRUSHES {
                if let Some((idx, _)) = self
                    .brushes
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, (_, _, used))| *used)
                {
                    self.brushes.swap_remove(idx);
                }
            }
            self.brushes.push((c, b.clone(), self.brush_tick));
            Ok(b)
        }
    }

    pub fn fill(&mut self, rect: D2D_RECT_F, color: Color) {
        let Ok(b) = self.brush(color) else { return };
        unsafe {
            self.d2d.FillRectangle(&rect, &b);
        }
    }

    pub fn fill_round(&mut self, rect: D2D_RECT_F, radius: f32, color: Color) {
        let Ok(b) = self.brush(color) else { return };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
        unsafe {
            self.d2d.FillRoundedRectangle(&rr, &b);
        }
    }

    pub fn stroke_round(&mut self, rect: D2D_RECT_F, radius: f32, color: Color, width: f32) {
        let Ok(b) = self.brush(color) else { return };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
        unsafe {
            self.d2d.DrawRoundedRectangle(&rr, &b, width, None);
        }
    }

    /// 绕 (cx,cy) 旋转整个绘制坐标系，用于旋转动画。
    pub fn push_rotation(&mut self, angle_deg: f32, cx: f32, cy: f32) {
        unsafe {
            let angle = angle_deg.to_radians();
            let m = Matrix3x2::translation(-cx, -cy)
                * Matrix3x2::rotation(angle)
                * Matrix3x2::translation(cx, cy);
            self.d2d.SetTransform(&m);
        }
    }

    pub fn reset_transform(&mut self) {
        unsafe {
            self.d2d.SetTransform(&Matrix3x2::identity());
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: Color, width: f32) {
        let Ok(b) = self.brush(color) else { return };
        unsafe {
            self.d2d.DrawLine(
                Vector2 { x: x0, y: y0 },
                Vector2 { x: x1, y: y1 },
                &b,
                width,
                None,
            );
        }
    }

    /// 纵向渐变填充，用来做顶部的压暗遮罩
    pub fn fill_vgradient(&mut self, rect: D2D_RECT_F, top: Color, bottom: Color) {
        let tc = top.d2d();
        let bc = bottom.d2d();
        let key = (rect.left, rect.top, rect.right, rect.bottom, tc, bc);
        let same = self.vgrad.as_ref().map(|(l, t, r, b, tc0, bc0, _)| {
            (*l - key.0).abs() < 0.01
                && (*t - key.1).abs() < 0.01
                && (*r - key.2).abs() < 0.01
                && (*b - key.3).abs() < 0.01
                && tc0.r == tc.r && tc0.g == tc.g && tc0.b == tc.b && tc0.a == tc.a
                && bc0.r == bc.r && bc0.g == bc.g && bc0.b == bc.b && bc0.a == bc.a
        }).unwrap_or(false);
        if !same {
            unsafe {
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: tc },
                    D2D1_GRADIENT_STOP { position: 1.0, color: bc },
                ];
                let Ok(collection) = self.d2d.CreateGradientStopCollection(
                    &stops,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_BUFFER_PRECISION_8BPC_UNORM,
                    D2D1_EXTEND_MODE_CLAMP,
                    D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
                ) else {
                    return;
                };
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { x: rect.left, y: rect.top },
                    endPoint: Vector2 { x: rect.left, y: rect.bottom },
                };
                let Ok(brush) = self.d2d.CreateLinearGradientBrush(&props, None, &collection) else {
                    return;
                };
                self.vgrad = Some((key.0, key.1, key.2, key.3, tc, bc, brush));
            }
        }
        if let Some((_, _, _, _, _, _, brush)) = &self.vgrad {
            unsafe {
                self.d2d.FillRectangle(&rect, brush);
            }
        }
    }

    fn format_for(&mut self, size: f32, align: Align) -> Result<IDWriteTextFormat> {
        let sb = size.to_bits();
        let ak = match align {
            Align::Left => 0u8,
            Align::Center => 1u8,
        };
        if let Some((_, f)) = self.text_formats.iter().find(|((s, a), _)| *s == sb && *a == ak) {
            return Ok(f.clone());
        }
        let fmt = make_format(&self.dwrite, size)?;
        unsafe {
            fmt.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            })?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if matches!(align, Align::Center) {
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
        }
        if self.text_formats.len() >= 48 {
            self.text_formats.remove(0);
        }
        self.text_formats.push(((sb, ak), fmt.clone()));
        Ok(fmt)
    }

    fn get_text_layout(
        &mut self,
        text: &str,
        size: f32,
        w: f32,
        h: f32,
        align: Align,
    ) -> Result<IDWriteTextLayout> {
        let wb = w.max(1.0).to_bits();
        let hb = h.max(1.0).to_bits();
        let sb = size.to_bits();
        let ak = match align {
            Align::Left => 0u8,
            Align::Center => 1u8,
        };
        self.layout_tick = self.layout_tick.wrapping_add(1);
        let tick = self.layout_tick;
        if let Some(pos) = self
            .text_layouts
            .iter()
            .position(|(t, s, ww, hh, a, _, _)| t == text && *s == sb && *ww == wb && *hh == hb && *a == ak)
        {
            let e = self.text_layouts.remove(pos);
            let layout = e.5.clone();
            self.text_layouts.push((e.0, e.1, e.2, e.3, e.4, e.5, tick));
            return Ok(layout);
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let fmt = self.format_for(size, align)?;
        let layout = unsafe {
            self.dwrite
                .CreateTextLayout(&wide, &fmt, w.max(1.0), h.max(1.0))?
        };
        if self.text_layouts.len() >= 512 {
            if let Some((idx, _)) = self
                .text_layouts
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, _, _, _, _, _, used))| *used)
            {
                self.text_layouts.remove(idx);
            }
        }
        self.text_layouts.push((
            text.to_string(),
            sb,
            wb,
            hb,
            ak,
            layout.clone(),
            tick,
        ));
        Ok(layout)
    }

    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let Ok(layout) = self.get_text_layout(text, size, 4096.0, 100.0, Align::Left) else {
            return text.chars().count() as f32 * size * 0.6;
        };
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_ok() {
                m.widthIncludingTrailingWhitespace
            } else {
                text.chars().count() as f32 * size * 0.6
            }
        }
    }

    pub fn push_clip(&mut self, rect: D2D_RECT_F) {
        unsafe {
            self.d2d.PushAxisAlignedClip(&rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&mut self) {
        unsafe {
            self.d2d.PopAxisAlignedClip();
        }
    }

    /// 透明图片背后的棋盘格。图案固定在屏幕上，不随缩放变化。
    pub fn fill_checker(&mut self, dst: D2D_RECT_F, dark: bool, opacity: f32) {
        let brush = match self.checker_brush(dark) {
            Some(b) => b,
            None => {
                let c = if dark { Color::rgb(34, 34, 38) } else { Color::rgb(230, 230, 230) };
                let c = Color(c.0, c.1, c.2, opacity);
                self.fill(dst, c);
                return;
            }
        };
        unsafe {
            brush.SetOpacity(opacity);
            self.d2d.FillRectangle(&dst, &brush);
        }
    }

    /// 亚克力表面的细颗粒噪点：一次性生成 96px 可平铺纹理，源屏幕坐标固定。
    pub fn fill_noise(&mut self, dst: D2D_RECT_F, opacity: f32) {
        if opacity <= 0.001 {
            return;
        }
        if self.noise_brush.is_none() {
            let n = 96usize;
            let mut px = vec![0u8; n * n * 4];
            let mut seed: u32 = 0x9E37_79B9;
            for i in 0..n * n {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let a = (seed & 0xFF) as u8;
                let v = if (seed & 0x100) != 0 { a } else { 0 };
                let o = i * 4;
                px[o] = v;
                px[o + 1] = v;
                px[o + 2] = v;
                px[o + 3] = a;
            }
            if let Ok(bmp) = self.upload(n as u32, n as u32, &px) {
                let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                    extendModeX: D2D1_EXTEND_MODE_WRAP,
                    extendModeY: D2D1_EXTEND_MODE_WRAP,
                    interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                };
                if let Ok(brush) = unsafe {
                    self.d2d
                        .CreateBitmapBrush(&bmp.0, Some(&props), None)
                } {
                    self.noise_brush = Some(brush);
                }
            }
        }
        if let Some(brush) = self.noise_brush.clone() {
            unsafe {
                brush.SetOpacity(opacity);
                self.d2d.FillRectangle(&dst, &brush);
            }
        }
    }

    fn checker_brush(&mut self, dark: bool) -> Option<ID2D1BitmapBrush1> {
        if let Some(b) = if dark { &self.checker_dark } else { &self.checker_light } {
            return Some(b.clone());
        }
        // 20x20 的 2x2 棋盘，每格 10px
        let mut px = vec![0u8; 20 * 20 * 4];
        for y in 0..20usize {
            for x in 0..20usize {
                let even = (x / 10 + y / 10) % 2 == 0;
                let (r, g, b) = if dark {
                    if even { (46, 46, 50) } else { (32, 32, 36) }
                } else if even {
                    (255, 255, 255)
                } else {
                    (214, 214, 214)
                };
                let i = (y * 20 + x) * 4;
                px[i] = b;
                px[i + 1] = g;
                px[i + 2] = r;
                px[i + 3] = 255;
            }
        }
        let bmp = self.upload(20, 20, &px).ok()?;
        let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        let brush = unsafe {
            self.d2d
                .CreateBitmapBrush(&bmp.0, Some(&props), None)
                .ok()?
        };
        if dark {
            self.checker_dark = Some(brush.clone());
        } else {
            self.checker_light = Some(brush.clone());
        }
        Some(brush)
    }

    fn ensure_pano(&mut self) -> bool {
        if self.pano.is_some() {
            return true;
        }
        unsafe {
            let vs_src = r#"
struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
VSOut vs_main(uint id : SV_VertexID) {
    float2 p = float2((id == 2) ? 3.0 : -1.0, (id == 1) ? 3.0 : -1.0);
    VSOut o;
    o.pos = float4(p, 0.0, 1.0);
    o.uv = float2((p.x + 1.0) * 0.5, 1.0 - (p.y + 1.0) * 0.5);
    return o;
}
"#;
            let ps_src = r#"
struct VSOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
cbuffer Pano : register(b0) {
    float4 right;
    float4 up;
    float4 forward;
    float4 params;
};
Texture2D tex : register(t0);
SamplerState samp : register(s0);
float4 ps_main(VSOut i) : SV_Target {
    float2 ndc = i.uv * 2.0 - 1.0;
    float tanHalf = params.x;
    float aspect = params.y;
    float3 dir = normalize(forward.xyz
        + ndc.x * tanHalf * aspect * right.xyz
        - ndc.y * tanHalf * up.xyz);
    float lon = atan2(dir.x, dir.z);
    float lat = asin(clamp(dir.y, -1.0, 1.0));
    float2 uv = float2(lon / 6.28318530718 + 0.5, 0.5 - lat / 3.14159265359);
    return tex.Sample(samp, uv);
}
"#;
            let compile = |src: &str, entry: &'static [u8], target: &'static [u8]| -> Option<ID3DBlob> {
                let mut code = None;
                let mut err = None;
                if D3DCompile(
                    src.as_ptr() as *const core::ffi::c_void,
                    src.len(),
                    None,
                    None,
                    None,
                    windows::core::PCSTR(entry.as_ptr()),
                    windows::core::PCSTR(target.as_ptr()),
                    0,
                    0,
                    &mut code,
                    Some(&mut err),
                )
                .is_err()
                {
                    if let Some(e) = err {
                        let bytes = std::slice::from_raw_parts(
                            e.GetBufferPointer() as *const u8,
                            e.GetBufferSize(),
                        );
                        crate::log::line(&format!(
                            "pano shader error: {}",
                            String::from_utf8_lossy(bytes)
                        ));
                    }
                    return None;
                }
                code
            };
            let Some(vs_blob) = compile(vs_src, b"vs_main\0", b"vs_5_0\0") else {
                return false;
            };
            let Some(ps_blob) = compile(ps_src, b"ps_main\0", b"ps_5_0\0") else {
                return false;
            };
            let mut vs = None;
            let mut ps = None;
            let mut sampler = None;
            let mut cb = None;
            if self
                .device
                .CreateVertexShader(
                    std::slice::from_raw_parts(
                        vs_blob.GetBufferPointer() as *const u8,
                        vs_blob.GetBufferSize(),
                    ),
                    None,
                    Some(&mut vs),
                )
                .is_err()
            {
                return false;
            }
            if self
                .device
                .CreatePixelShader(
                    std::slice::from_raw_parts(
                        ps_blob.GetBufferPointer() as *const u8,
                        ps_blob.GetBufferSize(),
                    ),
                    None,
                    Some(&mut ps),
                )
                .is_err()
            {
                return false;
            }
            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_WRAP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
            };
            if self
                .device
                .CreateSamplerState(&sd, Some(&mut sampler))
                .is_err()
            {
                return false;
            }
            let bd = D3D11_BUFFER_DESC {
                ByteWidth: 64,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            if self.device.CreateBuffer(&bd, None, Some(&mut cb)).is_err() {
                return false;
            }
            self.pano = Some(PanoState {
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                sampler: sampler.unwrap(),
                cb: cb.unwrap(),
                srv: None,
                _tex: None,
            });
            true
        }
    }

    /// 释放全景纹理与 pipeline，离开全景/切图/内存压力时调用。
    pub fn pano_clear(&mut self) {
        self.pano = None;
    }

    /// 上传 equirectangular 全景图到 GPU。像素是预乘 BGRA。
    pub fn pano_set_image(&mut self, width: u32, height: u32, pixels: &[u8]) -> bool {
        if width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || width as u64 * height as u64 > 16_000_000
        {
            return false;
        }
        if pixels.len() < (width as usize * height as usize * 4) {
            return false;
        }
        if !self.ensure_pano() {
            return false;
        }
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let data = D3D11_SUBRESOURCE_DATA {
                pSysMem: pixels.as_ptr() as *const core::ffi::c_void,
                SysMemPitch: width * 4,
                SysMemSlicePitch: 0,
            };
            let mut tex = None;
            let mut srv = None;
            if self
                .device
                .CreateTexture2D(&desc, Some(&data), Some(&mut tex))
                .is_err()
            {
                return false;
            }
            let tex = tex.unwrap();
            if self
                .device
                .CreateShaderResourceView(&tex, None, Some(&mut srv))
                .is_err()
            {
                return false;
            }
            if let Some(pano) = &mut self.pano {
                pano._tex = Some(tex);
                pano.srv = srv;
            }
            true
        }
    }

    /// 先渲染 360 全景到交换链，再让 D2D 在同一表面上画 UI。
    pub fn begin_panorama(
        &mut self,
        yaw: f32,
        pitch: f32,
        fov: f32,
        aspect: f32,
        viewport_w: f32,
    ) -> bool {
        if !self.ensure_pano() {
            return false;
        }
        let Some(pano) = &self.pano else { return false };
        let Some(srv) = &pano.srv else { return false };
        let (vs, ps, sampler, cb, srv) = (
            pano.vs.clone(),
            pano.ps.clone(),
            pano.sampler.clone(),
            pano.cb.clone(),
            srv.clone(),
        );
        unsafe {
            let back: ID3D11Texture2D = match self.swap.GetBuffer(0) {
                Ok(b) => b,
                Err(_) => return false,
            };
            let mut rtv = None;
            if self
                .device
                .CreateRenderTargetView(&back, None, Some(&mut rtv))
                .is_err()
            {
                return false;
            }
            let rtv = rtv.unwrap();
            let ctx = &self.context;
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: viewport_w.clamp(1.0, self.width as f32),
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            ctx.RSSetViewports(Some(&[vp]));
            ctx.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 1.0]);

            let (sy, cy) = yaw.sin_cos();
            let (sp, cp) = pitch.sin_cos();
            let forward = [cp * sy, sp, cp * cy];
            let right = [cy, 0.0, -sy];
            let up = [
                forward[1] * right[2] - forward[2] * right[1],
                forward[2] * right[0] - forward[0] * right[2],
                forward[0] * right[1] - forward[1] * right[0],
            ];
            let tan_half = (fov * 0.5).tan();
            let data: [f32; 16] = [
                right[0], right[1], right[2], 0.0,
                up[0], up[1], up[2], 0.0,
                forward[0], forward[1], forward[2], 0.0,
                tan_half, aspect, 0.0, 0.0,
            ];
            ctx.UpdateSubresource(
                &cb,
                0,
                None,
                data.as_ptr() as *const core::ffi::c_void,
                0,
                0,
            );
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&vs, None);
            ctx.PSSetShader(&ps, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(cb)]));
            ctx.PSSetShaderResources(0, Some(&[Some(srv)]));
            ctx.PSSetSamplers(0, Some(&[Some(sampler)]));
            ctx.Draw(3, 0);

            let surface: IDXGISurface = match back.cast() {
                Ok(s) => s,
                Err(_) => return false,
            };
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let Ok(target) = self.d2d.CreateBitmapFromDxgiSurface(&surface, Some(&props)) else {
                return false;
            };
            self.d2d.SetTarget(&target);
            self.d2d.BeginDraw();
            self.d2d.SetTransform(&Matrix3x2::identity());
        }
        true
    }

    /// 圆形裁剪：放大镜和圆形转场共用。
    pub fn push_circle_clip(&mut self, cx: f32, cy: f32, r: f32) -> bool {
        unsafe {
            let Ok(layer) = self.d2d.CreateLayer(None) else { return false };
            let ellipse = D2D1_ELLIPSE {
                point: Vector2 { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            };
            let Ok(geometry) = self.d2d_factory.CreateEllipseGeometry(&ellipse) else {
                return false;
            };
            let Ok(geometry) = geometry.cast::<ID2D1Geometry>() else {
                return false;
            };
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: rect(cx - r, cy - r, r * 2.0, r * 2.0),
                geometricMask: core::mem::ManuallyDrop::new(Some(geometry)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: core::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1(0),
            };
            self.d2d.PushLayer(&params, &layer);
            self.layer = Some(layer);
            true
        }
    }

    pub fn pop_circle_clip(&mut self) {
        if self.layer.take().is_some() {
            unsafe {
                self.d2d.PopLayer();
            }
        }
    }

    /// 反色显示：用 D2D 颜色矩阵在预乘 BGRA 空间里反转 RGB，
    /// 同时把 alpha 乘以 opacity，保持淡入淡出正确。
    pub fn image_inverted(
        &mut self,
        bmp: &Bitmap,
        dst: D2D_RECT_F,
        opacity: f32,
        pixelated: bool,
        high_quality: bool,
    ) {
        let Some(effect) = self.invert_effect.clone() else {
            if pixelated {
                self.image_pixelated(bmp, dst, opacity);
            } else {
                self.image(bmp, dst, opacity, high_quality);
            }
            return;
        };
        unsafe {
            let size = bmp.0.GetSize();
            if size.width <= 0.0 || size.height <= 0.0 {
                return;
            }
            let k = opacity.clamp(0.0, 1.0);
            let matrix: [f32; 20] = [
                -k, 0.0, 0.0, 0.0, // R input
                0.0, -k, 0.0, 0.0, // G input
                0.0, 0.0, -k, 0.0, // B input
                k, k, k, k,        // A input
                0.0, 0.0, 0.0, 0.0, // constant
            ];
            let bytes = std::slice::from_raw_parts(
                matrix.as_ptr() as *const u8,
                std::mem::size_of_val(&matrix),
            );
            if effect
                .SetValue(0, D2D1_PROPERTY_TYPE_MATRIX_5X4, bytes)
                .is_err()
            {
                return;
            }
            effect.SetInput(0, &bmp.0, true);
            let mut current = Matrix3x2::identity();
            self.d2d.GetTransform(&mut current);
            let transform = Matrix3x2::scale(
                (dst.right - dst.left) / size.width,
                (dst.bottom - dst.top) / size.height,
            ) * Matrix3x2::translation(dst.left, dst.top)
                * current;
            self.d2d.SetTransform(&transform);
            if let Ok(output) = effect.GetOutput() {
                let mode = if pixelated {
                    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                } else if high_quality {
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
                } else {
                    D2D1_INTERPOLATION_MODE_LINEAR
                };
                self.d2d.DrawImage(
                    &output,
                    None,
                    None,
                    mode,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            }
            self.d2d.SetTransform(&current);
        }
    }

    /// 像素图标放大：最近邻，避免插值糊成一团
    pub fn image_pixelated(&mut self, bmp: &Bitmap, dst: D2D_RECT_F, opacity: f32) {
        unsafe {
            self.d2d.DrawBitmap(
                &bmp.0,
                Some(&dst),
                opacity,
                D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
                None,
            );
        }
    }

    pub fn image(&mut self, bmp: &Bitmap, dst: D2D_RECT_F, opacity: f32, high_quality: bool) {
        let mode = if high_quality {
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        };
        unsafe {
            self.d2d.DrawBitmap(&bmp.0, Some(&dst), opacity, mode, None, None);
        }
    }

    /// 只画位图的一块区域，用于放大镜高分辨率图还没到时先显示当前图。
    pub fn image_region(
        &mut self,
        bmp: &Bitmap,
        src: D2D_RECT_F,
        dst: D2D_RECT_F,
        opacity: f32,
        high_quality: bool,
    ) {
        let mode = if high_quality {
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        };
        unsafe {
            self.d2d
                .DrawBitmap(&bmp.0, Some(&dst), opacity, mode, Some(&src), None);
        }
    }

    /// 用 Segoe MDL2 Assets 画一个图标字形，整体尺寸统一。
    pub fn icon(&mut self, glyph: char, r: D2D_RECT_F, color: Color) -> Result<()> {
        let w = (r.right - r.left).max(1.0);
        let h = (r.bottom - r.top).max(1.0);
        let wb = w.to_bits();
        let hb = h.to_bits();
        self.layout_tick = self.layout_tick.wrapping_add(1);
        let tick = self.layout_tick;
        let layout = if let Some(pos) = self
            .icon_layouts
            .iter()
            .position(|(c, ww, hh, _, _)| *c == glyph && *ww == wb && *hh == hb)
        {
            let e = self.icon_layouts.remove(pos);
            let layout = e.3.clone();
            self.icon_layouts.push((e.0, e.1, e.2, e.3, tick));
            layout
        } else {
            let mut buf = [0u16; 2];
            let wide = glyph.encode_utf16(&mut buf);
            let layout = unsafe {
                self.dwrite
                    .CreateTextLayout(wide, &self.icon_format, w, h)?
            };
            if self.icon_layouts.len() >= 128 {
                self.icon_layouts.remove(0);
            }
            self.icon_layouts.push((glyph, wb, hb, layout.clone(), tick));
            layout
        };
        let b = self.brush(color)?;
        unsafe {
            self.d2d.DrawTextLayout(
                Vector2 { x: r.left, y: r.top },
                &layout,
                &b,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    pub fn text(
        &mut self,
        text: &str,
        rect: D2D_RECT_F,
        size: f32,
        color: Color,
        align: Align,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let layout = self.get_text_layout(
            text,
            size,
            rect.right - rect.left,
            rect.bottom - rect.top,
            align,
        )?;
        let b = self.brush(color)?;
        unsafe {
            self.d2d.DrawTextLayout(
                Vector2 { x: rect.left, y: rect.top },
                &layout,
                &b,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    /// 上传一帧 RGBA（预乘 BGRA）到 GPU；同尺寸纹理优先复用池内对象。
    pub fn upload(&mut self, width: u32, height: u32, pixels: &[u8]) -> Result<Bitmap> {
        let bench_t0 = if crate::log::bench_enabled() && pixels.len() >= 4 * 1024 * 1024 {
            Some(std::time::Instant::now())
        } else {
            None
        };
        if width == 0 || height == 0 {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG));
        }
        let need = width as usize * height as usize * 4;
        if pixels.len() < need {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG));
        }
        if let Some(pos) = self
            .bitmap_pool
            .iter()
            .position(|(w, h, _)| *w == width && *h == height)
        {
            let (w, h, bmp) = self.bitmap_pool.remove(pos);
            self.bitmap_pool_bytes = self.bitmap_pool_bytes.saturating_sub(w as usize * h as usize * 4);
            let ok = unsafe {
                bmp.CopyFromMemory(None, pixels.as_ptr() as *const core::ffi::c_void, width * 4)
                    .is_ok()
            };
            if ok {
                if let Some(t) = bench_t0 {
                    crate::log::line(&format!(
                        "bench upload {}x{} {:.1}ms (reuse)",
                        width,
                        height,
                        t.elapsed().as_secs_f64() * 1000.0
                    ));
                }
                return Ok(Bitmap(bmp));
            }
            // 复用失败就丢弃后回退到新建。
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: Default::default(),
            ..Default::default()
        };
        unsafe {
            let bmp = self.d2d.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(pixels.as_ptr() as _),
                width * 4,
                &props,
            )?;
            if let Some(t) = bench_t0 {
                crate::log::line(&format!(
                    "bench upload {}x{} {:.1}ms",
                    width,
                    height,
                    t.elapsed().as_secs_f64() * 1000.0
                ));
            }
            Ok(Bitmap(bmp))
        }
    }

}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
}

fn make_icon_format(dwrite: &IDWriteFactory) -> Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            windows::core::w!("Segoe MDL2 Assets"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            16.0,
            windows::core::w!("en-US"),
        )?;
        fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(fmt)
    }
}

fn make_format(dwrite: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            windows::core::w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            windows::core::w!("zh-CN"),
        )?;
        let _ = DWRITE_MEASURING_MODE_NATURAL;
        Ok(fmt)
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

