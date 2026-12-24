//! Somewhere to draw: a swap chain shown in a window, or a plain texture.
use crate::gpu::Gpu;
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{Direct3D11::*, DirectComposition::*, Dxgi::Common::*, Dxgi::*, Gdi::ClientToScreen},
        UI::WindowsAndMessaging::{GetClientRect, GetCursorPos},
    },
    core::Result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A window handle belonging to this process.
    Window(isize),
    /// The same, but drawn behind the window's children, so a see-through one can sit on top.
    Behind(isize),
    /// Nothing on screen; used for thumbnails and tests.
    Offscreen,
}

fn srgb_target(gpu: &Gpu, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
    let desc = D3D11_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
        ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    let mut view = None;
    unsafe { gpu.device.CreateRenderTargetView(texture, Some(&desc), Some(&mut view))? };
    Ok(view.unwrap())
}

/// A texture that can be drawn to, sampled and read back.
pub struct Canvas {
    pub texture: ID3D11Texture2D,
    pub target: ID3D11RenderTargetView,
    pub view: ID3D11ShaderResourceView,
}

impl Canvas {
    pub fn new(gpu: &Gpu, size: (u32, u32)) -> Result<Self> {
        let texture = gpu.texture(
            &D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_TYPELESS,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            },
            None,
        )?;
        let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            ViewDimension: windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 },
            },
        };
        let mut view = None;
        unsafe { gpu.device.CreateShaderResourceView(&texture, Some(&desc), Some(&mut view))? };
        Ok(Self { target: srgb_target(gpu, &texture)?, view: view.unwrap(), texture })
    }
}

struct Shown {
    chain: IDXGISwapChain1,
    back: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    // Keep the window's composition tree alive.
    _composition: (IDCompositionTarget, IDCompositionVisual),
}

pub struct Surface {
    pub kind: Target,
    pub size: (u32, u32),
    shown: Option<Shown>,
}

impl Surface {
    pub fn new(gpu: &Gpu, kind: Target, size: (u32, u32)) -> Result<Self> {
        let size = (size.0.max(1), size.1.max(1));
        let (hwnd, on_top) = match kind {
            Target::Window(hwnd) => (hwnd, true),
            Target::Behind(hwnd) => (hwnd, false),
            Target::Offscreen => return Ok(Self { kind, size, shown: None }),
        };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        unsafe {
            let chain = gpu.factory.CreateSwapChainForComposition(&gpu.device, &desc, None)?;
            let target = gpu.composition.CreateTargetForHwnd(HWND(hwnd as _), on_top)?;
            let visual = gpu.composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            gpu.composition.Commit()?;
            let back: ID3D11Texture2D = chain.GetBuffer(0)?;
            let shown = Shown { target: srgb_target(gpu, &back)?, back, chain, _composition: (target, visual) };
            Ok(Self { kind, size, shown: Some(shown) })
        }
    }

    /// Changes size in place. The old picture stays up, stretched, until the next one is drawn.
    pub fn resize(&mut self, gpu: &Gpu, size: (u32, u32)) -> Result<()> {
        let size = (size.0.max(1), size.1.max(1));
        if let Some(Shown { chain, back, target, _composition }) = self.shown.take() {
            // Windows refuses while anything still refers to the old buffers.
            drop((back, target));
            unsafe {
                gpu.ctx.ClearState();
                gpu.ctx.Flush();
                chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                let back: ID3D11Texture2D = chain.GetBuffer(0)?;
                self.shown = Some(Shown { target: srgb_target(gpu, &back)?, back, chain, _composition });
            }
        }
        self.size = size;
        Ok(())
    }

    pub fn target(&self) -> Option<&ID3D11RenderTargetView> {
        self.shown.as_ref().map(|s| &s.target)
    }

    pub fn back_buffer(&self) -> Option<&ID3D11Texture2D> {
        self.shown.as_ref().map(|s| &s.back)
    }

    pub fn present(&self) -> Result<()> {
        match &self.shown {
            // Frames are already timed to the refresh, so there is nothing to wait for.
            Some(s) => unsafe { s.chain.Present(0, DXGI_PRESENT(0)).ok() },
            None => Ok(()),
        }
    }

    /// Cursor position over this surface: -1..=1 on both axes, or `None` when it is elsewhere.
    pub fn cursor(&self) -> Option<[f32; 2]> {
        let (Target::Window(hwnd) | Target::Behind(hwnd)) = self.kind else { return None };
        let hwnd = HWND(hwnd as _);
        let (mut cursor, mut origin, mut rect) = (POINT::default(), POINT::default(), RECT::default());
        unsafe {
            GetCursorPos(&mut cursor).ok()?;
            GetClientRect(hwnd, &mut rect).ok()?;
            if !ClientToScreen(hwnd, &mut origin).as_bool() || rect.right < 1 || rect.bottom < 1 {
                return None;
            }
        }
        let x = (cursor.x - origin.x) as f32 / rect.right as f32;
        let y = (cursor.y - origin.y) as f32 / rect.bottom as f32;
        ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some([x * 2.0 - 1.0, y * 2.0 - 1.0])
    }
}
