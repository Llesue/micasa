//! 基于 Windows.UI.Composition 的实验性亚克力背景。
//!
//! 底层使用 CompositionBackdropBrush + D2D GaussianBlur 效果图，
//! 上层用 ICompositorInterop 把现有 DXGI swapchain 包成 composition surface。
//! 与 DWM 的 DWMSBT_TRANSIENTWINDOW 不同，这里的模糊是应用自己的合成效果，
//! 用来验证窗口失焦后是否仍能保持实时模糊。

use std::mem::size_of;

use windows::core::{implement, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, HWND};
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::System::WinRT::Composition::{
    ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA,
    DQTYPE_THREAD_CURRENT,
};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionEffectBrush,
    CompositionEffectSourceParameter, CompositionStretch, CompositionSurfaceBrush, Compositor,
    ContainerVisual, ICompositionSurface, SpriteVisual, Visual,
};
use windows::Foundation::Numerics::Vector2;

macro_rules! wlog {
    ($e:expr, $name:literal) => {{
        let v = $e;
        if v.is_err() {
            crate::log::line(&format!("wuc FAIL at {}: {:?}", $name, v.as_ref().err()));
        }
        v?
    }};
}

struct SendSource(IGraphicsEffectSource);

// CompositionEffectSourceParameter 是 agile 的 WinRT 对象；windows-core 的
// 接口类型本身没有标 Send/Sync，这里仅用于把引用带过 #[implement] 的约束。
unsafe impl Send for SendSource {}
unsafe impl Sync for SendSource {}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlurEffect {
    source: SendSource,
    std_dev: f32,
}

impl IGraphicsEffectSource_Impl for GaussianBlurEffect_Impl {}

impl IGraphicsEffect_Impl for GaussianBlurEffect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlurEffect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(self.std_dev)?.cast::<IPropertyValue>(),
            1 => PropertyValue::CreateUInt32(
                D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32,
            )?
            .cast::<IPropertyValue>(),
            2 => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32)?
                .cast::<IPropertyValue>(),
            _ => Err(E_INVALIDARG.into()),
        }
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.0.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

fn make_effect_brush(
    compositor: &Compositor,
    backdrop: &CompositionBackdropBrush,
    std_dev: f32,
) -> Result<CompositionEffectBrush> {
    let source_param = CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?;
    let source: IGraphicsEffectSource = source_param.cast()?;
    let effect = GaussianBlurEffect {
        source: SendSource(source),
        std_dev,
    };
    let graphic: IGraphicsEffect = effect.into();
    let factory = compositor.CreateEffectFactory(&graphic)?;
    if let Ok(status) = factory.LoadStatus() {
        crate::log::line(&format!("wuc effect factory status={:?}", status));
    }
    let brush = factory.CreateBrush()?;
    let bbrush: CompositionBrush = backdrop.cast()?;
    brush.SetSourceParameter(&HSTRING::from("backdrop"), &bbrush)?;
    Ok(brush)
}

pub struct WucPresenter {
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    backdrop: SpriteVisual,
    _content: SpriteVisual,
    _backdrop_brush: CompositionBackdropBrush,
    effect_brush: CompositionEffectBrush,
    blur: f32,
    _surface_brush: CompositionSurfaceBrush,
    _surface: ICompositionSurface,
    _compositor: Compositor,
    _dqc: DispatcherQueueController,
}

impl WucPresenter {
    pub fn new(hwnd: HWND, swap: &IDXGISwapChain1, width: u32, height: u32) -> Result<Self> {
        let options = DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        };
        let dqc = unsafe { CreateDispatcherQueueController(options)? };
        crate::log::line("wuc dqc ok");

        let compositor = Compositor::new()?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = compositor.CreateContainerVisual()?;
        let root_visual: Visual = root.cast()?;
        root_visual.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        target.SetRoot(&root_visual)?;
        crate::log::line("wuc target ok");

        let backdrop_brush = wlog!(compositor.CreateBackdropBrush(), "CreateBackdropBrush");
        let effect_brush = wlog!(
            make_effect_brush(&compositor, &backdrop_brush, 24.0),
            "make_effect_brush"
        );
        let effect_brush_base: CompositionBrush = effect_brush.cast()?;
        crate::log::line("wuc effect ok");

        let backdrop = compositor.CreateSpriteVisual()?;
        let backdrop_visual: Visual = backdrop.cast()?;
        backdrop_visual.SetSize(Vector2 {
            x: width as f32,
            y: height as f32,
        })?;
        backdrop.SetBrush(&effect_brush_base)?;

        let interop: ICompositorInterop = compositor.cast()?;
        let surface = unsafe { interop.CreateCompositionSurfaceForSwapChain(swap)? };
        let surface_brush = compositor.CreateSurfaceBrush()?;
        surface_brush.SetSurface(&surface)?;
        surface_brush.SetStretch(CompositionStretch::Fill)?;
        let surface_brush_base: CompositionBrush = surface_brush.cast()?;
        let content = compositor.CreateSpriteVisual()?;
        let content_visual: Visual = content.cast()?;
        content_visual.SetSize(Vector2 {
            x: width as f32,
            y: height as f32,
        })?;
        content.SetBrush(&surface_brush_base)?;

        let children = root.Children()?;
        children.InsertAtBottom(&backdrop_visual)?;
        children.InsertAtTop(&content_visual)?;
        crate::log::line("wuc visuals ok");

        Ok(Self {
            _target: target,
            _root: root,
            backdrop,
            _content: content,
            _backdrop_brush: backdrop_brush,
            effect_brush,
            blur: 24.0,
            _surface_brush: surface_brush,
            _surface: surface,
            _compositor: compositor,
            _dqc: dqc,
        })
    }

    pub fn resize(&self, width: u32, height: u32) {
        let size = Vector2 {
            x: width as f32,
            y: height as f32,
        };
        if let Ok(v) = self.backdrop.cast::<Visual>() {
            let _ = v.SetSize(size);
        }
        if let Ok(v) = self._content.cast::<Visual>() {
            let _ = v.SetSize(size);
        }
    }

    pub fn set_backdrop_enabled(&self, enabled: bool) {
        if let Ok(v) = self.backdrop.cast::<Visual>() {
            let _ = v.SetIsVisible(enabled);
        }
    }

    pub fn set_blur(&mut self, std_dev: f32) {
        let std_dev = std_dev.clamp(0.01, 64.0);
        if (self.blur - std_dev).abs() < 0.05 {
            return;
        }
        match make_effect_brush(&self._compositor, &self._backdrop_brush, std_dev) {
            Ok(brush) => {
                let base: CompositionBrush = match brush.cast() {
                    Ok(b) => b,
                    Err(e) => {
                        crate::log::line(&format!("wuc blur cast FAIL {e}"));
                        return;
                    }
                };
                if let Err(e) = self.backdrop.SetBrush(&base) {
                    crate::log::line(&format!("wuc blur set FAIL {e}"));
                    return;
                }
                self.effect_brush = brush;
                self.blur = std_dev;
            }
            Err(e) => {
                crate::log::line(&format!("wuc blur FAIL {e}"));
            }
        }
    }
}
