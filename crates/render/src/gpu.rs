//! The Direct3D device and everything shared between surfaces.
use crate::constants::Constants;
use std::{collections::HashMap, ffi::c_void};
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::*, Direct3D11::*, DirectComposition::*, Dxgi::*,
        },
        System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize},
    },
    core::{Interface, Result},
};

static FULLSCREEN_VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fullscreen_vs.cso"));
static PICTURE_PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/picture.cso"));
static BLEND_PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/blend.cso"));
include!(concat!(env!("OUT_DIR"), "/scenes.rs"));

pub struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub factory: IDXGIFactory2,
    pub composition: IDCompositionDevice,
    vs: ID3D11VertexShader,
    pub picture_ps: ID3D11PixelShader,
    pub blend_ps: ID3D11PixelShader,
    scenes: HashMap<&'static str, ID3D11PixelShader>,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    alpha_blend: ID3D11BlendState,
}

/// The adapter that uses the least power; on laptops with two GPUs that matters a lot.
fn low_power_adapter() -> Option<IDXGIAdapter1> {
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory1::<IDXGIFactory1>().ok()?.cast().ok()?;
        (0..)
            .map_while(|i| factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_MINIMUM_POWER).ok())
            .find(|a| {
                a.GetDesc1().is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
                    // Virtual display adapters have no outputs or no real driver behind them.
                    && a.EnumOutputs(0).is_ok()
            })
    }
}

fn create_device(adapter: Option<&IDXGIAdapter1>, kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut ctx) = (None, None);
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    // One thread is plenty for a full-screen triangle; skip the driver's worker threads.
    let full = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
    let mut last = Ok(());
    for flags in [full, D3D11_CREATE_DEVICE_BGRA_SUPPORT] {
        last = unsafe {
            D3D11CreateDevice(
                adapter.map(|a| a.cast::<IDXGIAdapter>()).transpose()?.as_ref(),
                kind,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
        };
        if last.is_ok() {
            break;
        }
    }
    last?;
    Ok((device.unwrap(), ctx.unwrap()))
}

impl Gpu {
    pub fn new() -> Result<Self> {
        let software = || create_device(None, D3D_DRIVER_TYPE_WARP);
        // The variable lets a PC with a graphics card test what virtual machines get.
        let (device, ctx) = if std::env::var_os("LW_SOFTWARE_GPU").is_some() {
            software()?
        } else {
            low_power_adapter()
                .and_then(|a| create_device(Some(&a), D3D_DRIVER_TYPE_UNKNOWN).ok())
                .map_or_else(|| create_device(None, D3D_DRIVER_TYPE_HARDWARE), Ok)
                .or_else(|_| software())?
        };
        unsafe {
            // Media Foundation decodes on its own threads using this device.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice1 = device.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;

            let mut vs = None;
            device.CreateVertexShader(FULLSCREEN_VS, None, Some(&mut vs))?;
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<Constants>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut constants = None;
            device.CreateBuffer(&desc, None, Some(&mut constants))?;
            let desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_MIRROR,
                AddressV: D3D11_TEXTURE_ADDRESS_MIRROR,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&desc, Some(&mut sampler))?;
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_SRC_ALPHA,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ZERO,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut alpha_blend = None;
            device.CreateBlendState(&desc, Some(&mut alpha_blend))?;

            Ok(Self {
                picture_ps: pixel_shader(&device, PICTURE_PS)?,
                blend_ps: pixel_shader(&device, BLEND_PS)?,
                scenes: HashMap::new(),
                vs: vs.unwrap(),
                constants: constants.unwrap(),
                sampler: sampler.unwrap(),
                alpha_blend: alpha_blend.unwrap(),
                device,
                ctx,
                factory,
                composition,
            })
        }
    }

    pub fn scene(&mut self, name: &str) -> Option<ID3D11PixelShader> {
        let (name, code) = SCENES.iter().find(|(n, _)| *n == name)?;
        if !self.scenes.contains_key(name) {
            self.scenes.insert(name, pixel_shader(&self.device, code).ok()?);
        }
        self.scenes.get(name).cloned()
    }

    /// Runs a pixel shader over the whole target.
    pub fn draw(
        &self,
        target: &ID3D11RenderTargetView,
        size: (u32, u32),
        ps: &ID3D11PixelShader,
        constants: &Constants,
        textures: &[Option<ID3D11ShaderResourceView>],
        blend: bool,
    ) {
        let viewport = D3D11_VIEWPORT { Width: size.0 as f32, Height: size.1 as f32, MaxDepth: 1.0, ..Default::default() };
        unsafe {
            let ctx = &self.ctx;
            ctx.UpdateSubresource(&self.constants, 0, None, (constants as *const Constants).cast::<c_void>(), 0, 0);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.RSSetViewports(Some(&[viewport]));
            ctx.OMSetBlendState(blend.then_some(&self.alpha_blend), None, u32::MAX);
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            ctx.PSSetShaderResources(0, Some(textures));
            ctx.Draw(3, 0);
            // Unbind, so these textures can be written to or freed.
            ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }

    /// Hands cached driver memory back once nothing is being drawn.
    pub fn trim(&self) {
        unsafe {
            self.ctx.ClearState();
            self.ctx.Flush();
            if let Ok(dxgi) = self.device.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
            // We may sleep for hours. Let Windows give the memory to whatever is in use instead.
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    pub fn texture(&self, desc: &D3D11_TEXTURE2D_DESC, data: Option<&[D3D11_SUBRESOURCE_DATA]>) -> Result<ID3D11Texture2D> {
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(desc, data.map(<[_]>::as_ptr), Some(&mut texture))? };
        Ok(texture.unwrap())
    }

    pub fn view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
        let mut view = None;
        unsafe { self.device.CreateShaderResourceView(texture, None, Some(&mut view))? };
        Ok(view.unwrap())
    }

    /// Copies a BGRA texture back to memory as tightly packed RGB.
    pub fn read_rgb(&self, source: &ID3D11Texture2D) -> Result<(u32, u32, Vec<u8>)> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut desc);
            let staging = self.texture(
                &D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    MiscFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..desc
                },
                None,
            )?;
            self.ctx.CopyResource(&staging, source);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut rgb = Vec::with_capacity((desc.Width * desc.Height * 3) as usize);
            for y in 0..desc.Height as usize {
                let row = std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), desc.Width as usize * 4);
                rgb.extend(row.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]));
            }
            self.ctx.Unmap(&staging, 0);
            Ok((desc.Width, desc.Height, rgb))
        }
    }
}

fn pixel_shader(device: &ID3D11Device, code: &[u8]) -> Result<ID3D11PixelShader> {
    let mut shader = None;
    unsafe { device.CreatePixelShader(code, None, Some(&mut shader))? };
    Ok(shader.unwrap())
}
