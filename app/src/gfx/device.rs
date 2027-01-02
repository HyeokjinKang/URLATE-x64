//! Direct3D 11 device, swap chain and the single draw pipeline.

use super::canvas::{Canvas, Instance, RAMP_ROWS, RAMP_WIDTH};
use super::text::Fonts;
use super::texture::{Texture, Upload};
use crate::platform::display;
use std::mem::size_of;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{BOOL, Error, Interface, PCSTR, Result, s};

const SHADERS: &str = include_str!("shaders.hlsl");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    Hardware,
    Warp,
}

struct Pipeline {
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    constants: ID3D11Buffer,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    sampler: ID3D11SamplerState,
    glyphs: ID3D11Texture2D,
    glyphs_view: ID3D11ShaderResourceView,
    glyphs_size: u32,
    ramps: ID3D11Texture2D,
    ramps_view: ID3D11ShaderResourceView,
}

/// Picture that is not of the size of the window
struct Scene {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    target: ID3D11RenderTargetView,
}

pub struct Device {
    id: u64,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: Option<IDXGISwapChain1>,
    waitable: HANDLE,
    has_tearing: bool,
    target: Option<ID3D11RenderTargetView>,
    offscreen: Option<ID3D11Texture2D>,
    scene: Option<Scene>,
    /// Copy of the frame for shapes that blur what is below them
    behind: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
    pipeline: Pipeline,
    instances: ID3D11Buffer,
    capacity: usize,
    width: u32,
    height: u32,
    /// Size that is drawn in
    picture: (u32, u32),
    pub adapter: String,
}

impl Drop for Device {
    fn drop(&mut self) {
        if !self.waitable.is_invalid() {
            // SAFETY: the handle came from GetFrameLatencyWaitableObject and is closed once.
            unsafe {
                let _ = CloseHandle(self.waitable);
            }
        }
    }
}

fn create_raw(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let mut device = None;
    let mut context = None;
    // SAFETY: the out pointers are valid for the call.
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    Ok((device.ok_or_else(Error::empty)?, context.ok_or_else(Error::empty)?))
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    // SAFETY: the source outlives the call and the out pointers are valid.
    let result = unsafe {
        D3DCompile(
            SHADERS.as_ptr().cast(),
            SHADERS.len(),
            None,
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(error) = result {
        let detail = errors.map_or(String::new(), |blob| String::from_utf8_lossy(blob_bytes(&blob)).into_owned());
        return Err(Error::new(error.code(), format!("Shader: {detail}")));
    }
    code.ok_or_else(Error::empty)
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: the blob owns this memory for as long as it is borrowed.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

fn created<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(Error::empty)
}

impl Pipeline {
    fn new(device: &ID3D11Device, glyphs_size: u32) -> Result<Self> {
        let vertex_code = compile(s!("vs"), s!("vs_4_0"))?;
        let pixel_code = compile(s!("ps"), s!("ps_4_0"))?;
        let names = [
            (s!("BASIS"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("ORIGIN"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("BOUNDS"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("SHAPEA"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("SHAPEB"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("AXIS"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("COLORA"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("COLORB"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("MODE"), DXGI_FORMAT_R32G32B32A32_UINT),
            (s!("MASK"), DXGI_FORMAT_R32G32B32A32_FLOAT),
            (s!("TILT"), DXGI_FORMAT_R32G32B32A32_FLOAT),
        ];
        let elements = names.map(|(name, format)| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: D3D11_APPEND_ALIGNED_ELEMENT,
            InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
        });
        let mut vertex_shader = None;
        let mut pixel_shader = None;
        let mut layout = None;
        let mut constants = None;
        let mut blend = None;
        let mut raster = None;
        let mut sampler = None;
        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        // SAFETY: every description and out pointer is valid for its call.
        unsafe {
            device.CreateVertexShader(blob_bytes(&vertex_code), None, Some(&mut vertex_shader))?;
            device.CreatePixelShader(blob_bytes(&pixel_code), None, Some(&mut pixel_shader))?;
            device.CreateInputLayout(&elements, blob_bytes(&vertex_code), Some(&mut layout))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 16,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    ScissorEnable: true.into(),
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
        }
        let (glyphs, glyphs_view) = plain_texture(device, glyphs_size, glyphs_size, DXGI_FORMAT_R8_UNORM)?;
        let (ramps, ramps_view) =
            plain_texture(device, RAMP_WIDTH as u32, RAMP_ROWS as u32, DXGI_FORMAT_R8G8B8A8_UNORM)?;
        Ok(Self {
            vertex_shader: created(vertex_shader)?,
            pixel_shader: created(pixel_shader)?,
            layout: created(layout)?,
            constants: created(constants)?,
            blend: created(blend)?,
            raster: created(raster)?,
            sampler: created(sampler)?,
            glyphs,
            glyphs_view,
            glyphs_size,
            ramps,
            ramps_view,
        })
    }
}

fn plain_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let mut texture = None;
    let mut view = None;
    // SAFETY: the description and out pointers are valid for their calls.
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut texture))?;
        let texture: ID3D11Texture2D = created(texture)?;
        device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
        Ok((texture, created(view)?))
    }
}

fn instance_buffer(device: &ID3D11Device, capacity: usize) -> Result<ID3D11Buffer> {
    let mut buffer = None;
    // SAFETY: the description and out pointer are valid for the call.
    unsafe {
        device.CreateBuffer(
            &D3D11_BUFFER_DESC {
                ByteWidth: (capacity * size_of::<Instance>()) as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut buffer),
        )?;
    }
    created(buffer)
}

impl Device {
    /// `id` tells uploads of this device from those of a lost one.
    pub fn new(window: Option<HWND>, width: u32, height: u32, driver: Driver, id: u64) -> Result<Self> {
        let (device, context) = match driver {
            Driver::Hardware => create_raw(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create_raw(D3D_DRIVER_TYPE_WARP))?,
            Driver::Warp => create_raw(D3D_DRIVER_TYPE_WARP)?,
        };
        let pipeline = Pipeline::new(&device, super::text::ATLAS_SIZE)?;
        let capacity = 4096;
        let instances = instance_buffer(&device, capacity)?;
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: plain COM calls on live objects.
        let adapter = unsafe { dxgi.GetAdapter()? };
        // SAFETY: as above
        let adapter_name = unsafe { adapter.GetDesc() }.map_or(String::new(), |desc| {
            let end = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
            String::from_utf16_lossy(&desc.Description[..end])
        });
        let mut this = Self {
            id,
            device,
            context,
            swap_chain: None,
            waitable: HANDLE::default(),
            has_tearing: false,
            target: None,
            offscreen: None,
            scene: None,
            behind: None,
            pipeline,
            instances,
            capacity,
            width: width.max(1),
            height: height.max(1),
            picture: (width.max(1), height.max(1)),
            adapter: adapter_name,
        };
        match window {
            Some(window) => {
                // SAFETY: as above
                let factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
                this.create_swap_chain(&factory, window)?;
            }
            None => this.create_offscreen()?,
        }
        Ok(this)
    }

    fn create_swap_chain(&mut self, factory: &IDXGIFactory2, window: HWND) -> Result<()> {
        let mut allow = BOOL(0);
        if let Ok(factory) = factory.cast::<IDXGIFactory5>() {
            // SAFETY: the buffer is a BOOL, as this feature expects.
            let _ = unsafe {
                factory.CheckFeatureSupport(
                    DXGI_FEATURE_PRESENT_ALLOW_TEARING,
                    (&raw mut allow).cast(),
                    size_of::<BOOL>() as u32,
                )
            };
        }
        self.has_tearing = allow.as_bool();
        let mut desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: self.width,
            Height: self.height,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: self.swap_chain_flags(true).0 as u32,
            ..Default::default()
        };
        // SAFETY: the window belongs to this process and outlives the swap chain.
        let swap_chain = unsafe {
            factory.CreateSwapChainForHwnd(&self.device, window, &desc, None, None).or_else(|_| {
                desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
                factory.CreateSwapChainForHwnd(&self.device, window, &desc, None, None)
            })?
        };
        // SAFETY: plain COM calls on live objects.
        unsafe {
            let _ = factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            match swap_chain.cast::<IDXGISwapChain2>() {
                Ok(chain) => {
                    chain.SetMaximumFrameLatency(1)?;
                    self.waitable = chain.GetFrameLatencyWaitableObject();
                }
                Err(_) => self.device.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1)?,
            }
            self.swap_chain = Some(swap_chain);
        }
        self.create_target()
    }

    fn swap_chain_flags(&self, waitable: bool) -> DXGI_SWAP_CHAIN_FLAG {
        let mut flags = DXGI_SWAP_CHAIN_FLAG(0);
        if waitable {
            flags |= DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        }
        if self.has_tearing {
            flags |= DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;
        }
        flags
    }

    fn create_offscreen(&mut self) -> Result<()> {
        let mut texture = None;
        // SAFETY: the description and out pointer are valid for the call.
        unsafe {
            self.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: self.width,
                    Height: self.height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut texture),
            )?;
        }
        self.offscreen = texture;
        self.create_target()
    }

    fn back_buffer(&self) -> Result<ID3D11Texture2D> {
        match (&self.swap_chain, &self.offscreen) {
            // SAFETY: plain COM call on a live object.
            (Some(chain), _) => unsafe { chain.GetBuffer(0) },
            (None, Some(texture)) => Ok(texture.clone()),
            (None, None) => Err(Error::empty()),
        }
    }

    fn create_target(&mut self) -> Result<()> {
        let buffer = self.back_buffer()?;
        let mut target = None;
        // SAFETY: the out pointer is valid for the call.
        unsafe { self.device.CreateRenderTargetView(&buffer, None, Some(&mut target))? };
        self.target = target;
        Ok(())
    }

    /// Fit the buffers to the window and to the picture that is drawn for it.
    pub fn resize(&mut self, (width, height): (u32, u32), picture: (u32, u32)) -> Result<()> {
        if (width, height) != (self.width, self.height) {
            self.resize_window(width, height)?;
        }
        if picture != self.picture || self.scene.is_some() != (picture != (width, height)) {
            self.behind = None;
            self.scene = None;
            self.picture = picture;
            if picture != (width, height) {
                self.scene = Some(self.create_scene()?);
            }
        }
        Ok(())
    }

    fn create_scene(&self) -> Result<Scene> {
        let (texture, view) = self.picture_texture(false)?;
        let mut target = None;
        // SAFETY: the out pointer is valid for the call.
        unsafe { self.device.CreateRenderTargetView(&texture, None, Some(&mut target))? };
        Ok(Scene { texture, view, target: created(target)? })
    }

    fn resize_window(&mut self, width: u32, height: u32) -> Result<()> {
        (self.width, self.height) = (width, height);
        self.target = None;
        // SAFETY: no reference to the old buffers is left, which ResizeBuffers requires.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
        match &self.swap_chain {
            // SAFETY: as above
            Some(chain) => unsafe {
                chain.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, self.swap_chain_flags(true))?;
            },
            None => return self.create_offscreen(),
        }
        self.create_target()
    }

    /// Signaled when the next frame can start. None when `present` waits instead.
    pub fn frame_handle(&self) -> Option<HANDLE> {
        (!self.waitable.is_invalid()).then_some(self.waitable)
    }

    /* ---- Drawing --------------------------------------------------------------- */

    fn view_of(&self, texture: &Texture) -> Result<ID3D11ShaderResourceView> {
        if let Some(upload) = &*texture.upload.borrow()
            && upload.device == self.id
        {
            return Ok(upload.view.clone());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: texture.width(),
            Height: texture.height(),
            MipLevels: 0,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            ..Default::default()
        };
        let mut resource = None;
        let mut view = None;
        // SAFETY: `pixels` holds height rows of width * 4 bytes, and the out pointers are valid.
        let view = unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut resource))?;
            let resource: ID3D11Texture2D = created(resource)?;
            self.context.UpdateSubresource(&resource, 0, None, texture.pixels.as_ptr().cast(), texture.width() * 4, 0);
            self.device.CreateShaderResourceView(&resource, None, Some(&mut view))?;
            let view = created(view)?;
            self.context.GenerateMips(&view);
            view
        };
        *texture.upload.borrow_mut() = Some(Upload { device: self.id, view: view.clone() });
        Ok(view)
    }

    fn upload_glyphs(&mut self, fonts: &mut Fonts) -> Result<()> {
        if self.pipeline.glyphs_size != fonts.atlas_size() {
            let size = fonts.atlas_size();
            let (glyphs, view) = plain_texture(&self.device, size, size, DXGI_FORMAT_R8_UNORM)?;
            self.pipeline.glyphs = glyphs;
            self.pipeline.glyphs_view = view;
            self.pipeline.glyphs_size = size;
        }
        if let Some((x, y, w, h)) = fonts.take_dirty(self.id) {
            let size = fonts.atlas_size();
            let area = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
            // SAFETY: the box lies inside the atlas, whose rows are `size` bytes.
            unsafe {
                self.context.UpdateSubresource(
                    &self.pipeline.glyphs,
                    0,
                    Some(&area),
                    fonts.atlas()[(y * size + x) as usize..].as_ptr().cast(),
                    size,
                    0,
                );
            }
        }
        Ok(())
    }

    fn picture_texture(&self, has_mips: bool) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        let misc = if has_mips { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: self.picture.0,
            Height: self.picture.1,
            MipLevels: u32::from(!has_mips),
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            MiscFlags: misc,
            ..Default::default()
        };
        let mut texture = None;
        let mut view = None;
        // SAFETY: the description and out pointers are valid for their calls.
        unsafe {
            self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture: ID3D11Texture2D = created(texture)?;
            self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok((texture, created(view)?))
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, clear: [f32; 4]) -> Result<()> {
        self.upload_glyphs(fonts)?;
        if canvas.instances.len() > self.capacity {
            self.capacity = canvas.instances.len().next_power_of_two();
            self.instances = instance_buffer(&self.device, self.capacity)?;
        }
        let (target, source) = match &self.scene {
            Some(scene) => (scene.target.clone(), scene.texture.clone()),
            None => (self.target.clone().ok_or_else(Error::empty)?, self.back_buffer()?),
        };
        let (width, height) = (self.picture.0 as f32, self.picture.1 as f32);
        let context = &self.context;
        let p = &self.pipeline;
        // SAFETY: every bound object is alive, the mapped buffer holds `capacity` instances and the
        // pointers passed by reference are valid for their calls.
        unsafe {
            if canvas.ramps_dirty {
                canvas.ramps_dirty = false;
                context.UpdateSubresource(&p.ramps, 0, None, canvas.ramps.as_ptr().cast(), (RAMP_WIDTH * 4) as u32, 0);
            }
            context.UpdateSubresource(&p.constants, 0, None, [width, height, 0.0, 0.0].as_ptr().cast(), 0, 0);
            if !canvas.instances.is_empty() {
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&self.instances, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
                std::ptr::copy_nonoverlapping(canvas.instances.as_ptr(), mapped.pData.cast(), canvas.instances.len());
                context.Unmap(&self.instances, 0);
            }

            context.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            context.ClearRenderTargetView(&target, &clear);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width,
                Height: height,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.RSSetState(&p.raster);
            context.OMSetBlendState(&p.blend, None, u32::MAX);
            context.IASetInputLayout(&p.layout);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            let stride = size_of::<Instance>() as u32;
            context.IASetVertexBuffers(0, 1, Some(&Some(self.instances.clone())), Some(&stride), Some(&0));
            context.VSSetShader(&p.vertex_shader, None);
            context.VSSetConstantBuffers(0, Some(&[Some(p.constants.clone())]));
            context.PSSetShader(&p.pixel_shader, None);
            context.PSSetConstantBuffers(0, Some(&[Some(p.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(p.sampler.clone())]));
            context.PSSetShaderResources(1, Some(&[Some(p.glyphs_view.clone()), Some(p.ramps_view.clone())]));

            for batch in &canvas.batches {
                let clip =
                    batch.clip.map_or(RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 }, |c| RECT {
                        left: c.x.round() as i32,
                        top: c.y.round() as i32,
                        right: c.right().round() as i32,
                        bottom: c.bottom().round() as i32,
                    });
                context.RSSetScissorRects(Some(&[clip]));
                if batch.is_frost {
                    if self.behind.is_none() {
                        self.behind = Some(self.picture_texture(true)?);
                    }
                    if let Some((texture, view)) = &self.behind {
                        context.PSSetShaderResources(0, Some(&[None]));
                        context.CopySubresourceRegion(texture, 0, 0, 0, 0, &source, 0, None);
                        context.GenerateMips(view);
                        context.PSSetShaderResources(0, Some(&[Some(view.clone())]));
                    }
                } else if let Some(texture) = &batch.texture {
                    let view = self.view_of(texture)?;
                    context.PSSetShaderResources(0, Some(&[Some(view)]));
                }
                context.DrawInstanced(4, batch.count, 0, batch.start);
            }
        }
        self.scene.as_ref().map_or(Ok(()), |scene| self.show_scene(scene))
    }

    /// Scale the picture to the window. The pipeline is still set up from drawing it.
    fn show_scene(&self, scene: &Scene) -> Result<()> {
        let target = self.target.clone().ok_or_else(Error::empty)?;
        let instance = Instance::image(display::fit(self.picture, (self.width, self.height)));
        let (width, height) = (self.width as f32, self.height as f32);
        let context = &self.context;
        // SAFETY: every bound object is alive, the mapped buffer holds at least one instance and the
        // pointers passed by reference are valid for their calls.
        unsafe {
            let size = [width, height, 0.0, 0.0];
            context.UpdateSubresource(&self.pipeline.constants, 0, None, size.as_ptr().cast(), 0, 0);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&self.instances, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            mapped.pData.cast::<Instance>().write(instance);
            context.Unmap(&self.instances, 0);

            context.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            context.ClearRenderTargetView(&target, &[0.0, 0.0, 0.0, 1.0]);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width,
                Height: height,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.RSSetScissorRects(Some(&[RECT {
                left: 0,
                top: 0,
                right: self.width as i32,
                bottom: self.height as i32,
            }]));
            context.PSSetShaderResources(0, Some(&[Some(scene.view.clone())]));
            context.DrawInstanced(4, 1, 0, 0);
            context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }

    /// Show the frame. Err means the device is lost.
    pub fn present(&self, vsync: bool) -> Result<()> {
        let Some(chain) = &self.swap_chain else { return Ok(()) };
        let flags = if !vsync && self.has_tearing { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) };
        // SAFETY: plain COM call on a live object.
        unsafe { chain.Present(u32::from(vsync), flags).ok() }
    }

    /// Copy of what was last drawn, as RGBA.
    pub fn read_back(&self) -> Result<image::RgbaImage> {
        let source = self.back_buffer()?;
        let mut staging = None;
        let mut pixels = Vec::with_capacity((self.width * self.height * 4) as usize);
        // SAFETY: the staging texture has the size and format of the source, and rows are read within RowPitch.
        unsafe {
            self.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: self.width,
                    Height: self.height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut staging),
            )?;
            let staging: ID3D11Texture2D = created(staging)?;
            self.context.CopyResource(&staging, &source);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for y in 0..self.height {
                let row = mapped.pData.cast::<u8>().add((y * mapped.RowPitch) as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(row, (self.width * 4) as usize));
            }
            self.context.Unmap(&staging, 0);
        }
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
        image::RgbaImage::from_raw(self.width, self.height, pixels).ok_or_else(Error::empty)
    }
}
