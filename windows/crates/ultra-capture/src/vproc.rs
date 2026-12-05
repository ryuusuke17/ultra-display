use anyhow::Context;
use tracing::warn;
use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
    ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

const NV12_RING_SIZE: usize = 8;

struct GpuVproc {
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output_views: Vec<ID3D11VideoProcessorOutputView>,
}

pub struct Nv12Converter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    src_width: u32,
    src_height: u32,
    out_width: u32,
    out_height: u32,
    nv12_ring: Vec<ID3D11Texture2D>,
    ring_idx: usize,
    gpu_vproc: Option<GpuVproc>,
}

impl Nv12Converter {
    pub fn new(
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        src_width: u32,
        src_height: u32,
        out_width: u32,
        out_height: u32,
    ) -> anyhow::Result<Self> {
        unsafe {
            let nv12_desc = D3D11_TEXTURE2D_DESC {
                Width: out_width,
                Height: out_height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut nv12_ring = Vec::with_capacity(NV12_RING_SIZE);
            for _ in 0..NV12_RING_SIZE {
                let mut tex = None;
                device
                    .CreateTexture2D(&nv12_desc, None, Some(&mut tex))
                    .context("CreateTexture2D NV12 failed")?;
                nv12_ring.push(tex.context("null NV12 texture")?);
            }

            let gpu_vproc = Self::init_gpu_vproc(
                &device,
                &context,
                &nv12_ring,
                src_width,
                src_height,
                out_width,
                out_height,
            )
            .ok();

            if gpu_vproc.is_none() {
                warn!("ID3D11VideoProcessor unavailable, using CPU NV12 fallback");
            }

            Ok(Self {
                device,
                context,
                src_width,
                src_height,
                out_width,
                out_height,
                nv12_ring,
                ring_idx: 0,
                gpu_vproc,
            })
        }
    }

    unsafe fn init_gpu_vproc(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        nv12_ring: &[ID3D11Texture2D],
        src_width: u32,
        src_height: u32,
        out_width: u32,
        out_height: u32,
    ) -> anyhow::Result<GpuVproc> {
        let video_device: ID3D11VideoDevice = device.cast()?;
        let video_context: ID3D11VideoContext = context.cast()?;

        let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            },
            InputWidth: src_width,
            InputHeight: src_height,
            OutputFrameRate: DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            },
            OutputWidth: out_width,
            OutputHeight: out_height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };

        let enumerator = video_device.CreateVideoProcessorEnumerator(&content_desc)?;
        let processor = video_device.CreateVideoProcessor(&enumerator, 0)?;

        let src_rect = RECT {
            left: 0,
            top: 0,
            right: src_width as i32,
            bottom: src_height as i32,
        };
        let dst_rect = RECT {
            left: 0,
            top: 0,
            right: out_width as i32,
            bottom: out_height as i32,
        };
        video_context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&src_rect));
        video_context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&dst_rect));
        video_context.VideoProcessorSetOutputTargetRect(&processor, true, Some(&dst_rect));

        let out_view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous: std::mem::zeroed(),
        };
        let mut output_views = Vec::with_capacity(nv12_ring.len());
        for tex in nv12_ring {
            let mut out_view = None;
            video_device.CreateVideoProcessorOutputView(
                tex,
                &enumerator,
                &out_view_desc,
                Some(&mut out_view),
            )?;
            output_views.push(out_view.context("null output view")?);
        }

        Ok(GpuVproc {
            video_device,
            video_context,
            enumerator,
            processor,
            output_views,
        })
    }

    pub fn has_gpu_vproc(&self) -> bool {
        self.gpu_vproc.is_some()
    }

    pub fn convert_to_nv12(&mut self, bgra_tex: &ID3D11Texture2D) -> anyhow::Result<ID3D11Texture2D> {
        let slot = self.ring_idx % self.nv12_ring.len();
        self.ring_idx = (slot + 1) % self.nv12_ring.len();
        let target_tex = self.nv12_ring[slot].clone();
        unsafe {
            if let Some(vp) = &self.gpu_vproc {
                let in_view_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: std::mem::zeroed(),
                };
                let mut in_view: Option<ID3D11VideoProcessorInputView> = None;
                vp.video_device.CreateVideoProcessorInputView(
                    bgra_tex,
                    &vp.enumerator,
                    &in_view_desc,
                    Some(&mut in_view),
                )?;
                let in_view = in_view.context("null input view")?;
                let mut clean_stream: D3D11_VIDEO_PROCESSOR_STREAM = std::mem::zeroed();
                clean_stream.Enable = true.into();
                clean_stream.pInputSurface = std::mem::ManuallyDrop::new(Some(in_view));
                vp.video_context.VideoProcessorBlt(
                    &vp.processor,
                    &vp.output_views[slot],
                    0,
                    std::slice::from_ref(&clean_stream),
                )?;
                let _ = std::mem::ManuallyDrop::into_inner(clean_stream.pInputSurface);
                // Flush the D3D11 queue so downstream Media Foundation hardware DSP/VPU
                // encoders never read un-flushed (0x00 = green) NV12 surface memory.
                self.context.Flush();
                return Ok(target_tex);
            }

            // CPU staging fallback only when D3D11 VideoProcessor is unavailable
            self.convert_bgra_to_nv12_cpu(bgra_tex, &target_tex)
        }
    }

    unsafe fn convert_bgra_to_nv12_cpu(
        &self,
        bgra_tex: &ID3D11Texture2D,
        target_tex: &ID3D11Texture2D,
    ) -> anyhow::Result<ID3D11Texture2D> {
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: self.src_width,
            Height: self.src_height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        self.device
            .CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
        let staging = staging.context("null staging")?;
        self.context.CopyResource(&staging, bgra_tex);

        let mut mapped = Default::default();
        self.context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;

        let w = self.out_width as usize;
        let h = self.out_height as usize;
        let mut nv12 = vec![0u8; w * h + (w * h) / 2];
        let src_slice = std::slice::from_raw_parts(
            mapped.pData as *const u8,
            mapped.RowPitch as usize * self.src_height as usize,
        );

        for y in 0..h {
            let sy = y * self.src_height as usize / h;
            for x in 0..w {
                let sx = x * self.src_width as usize / w;
                let off = sy * mapped.RowPitch as usize + sx * 4;
                let b = src_slice[off] as i32;
                let g = src_slice[off + 1] as i32;
                let r = src_slice[off + 2] as i32;
                let luma = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
                nv12[y * w + x] = luma.clamp(0, 255) as u8;
                if (y & 1) == 0 && (x & 1) == 0 {
                    let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                    let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                    let uv_off = w * h + (y / 2) * w + x;
                    nv12[uv_off] = u.clamp(0, 255) as u8;
                    nv12[uv_off + 1] = v.clamp(0, 255) as u8;
                }
            }
        }
        self.context.Unmap(&staging, 0);
        self.context
            .UpdateSubresource(target_tex, 0, None, nv12.as_ptr() as *const _, w as u32, 0);
        self.context.Flush();
        Ok(target_tex.clone())
    }
}
