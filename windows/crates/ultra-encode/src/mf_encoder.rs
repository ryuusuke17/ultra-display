use crate::nvenc_probe::probe_nvenc;
use crate::{CodecKind, EncodedPacket, EncoderConfig, VideoEncoder};
use anyhow::Context;
use std::time::Instant;
use tracing::{debug, info, warn};
use ultra_proto::sps_patcher::patch_annex_b_low_latency;
use windows::core::{Interface, GUID, VARIANT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    eAVEncCommonRateControlMode_LowDelayVBR, eAVEncH264VProfile_Main,
    eAVEncH265VProfile_Main_420_8, ICodecAPI, IMFActivate, IMFAttributes, IMFDXGIDeviceManager,
    IMFMediaBuffer, IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFShutdown, IMFTransform,
    MFCreateAlignedMemoryBuffer, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFStartup,
    MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, CODECAPI_AVEncCommonBufferSize, CODECAPI_AVEncCommonLowLatency,
    CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonMeanBitRate,
    CODECAPI_AVEncCommonQualityVsSpeed, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVEncVideoMaxKeyframeDistance,
    CODECAPI_AVLowLatencyMode,
    MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, METransformHaveOutput, METransformNeedInput,
    MFSTARTUP_NOSOCKET, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT,
    MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT,
    MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_OF_STREAM,
    MFT_MESSAGE_NOTIFY_END_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_INFO,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MF_E_NO_EVENTS_AVAILABLE,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

#[inline]
fn pack_u32_pair(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
}

fn make_variant_bool(v: bool) -> VARIANT {
    VARIANT::from(v)
}

fn make_variant_u32(v: u32) -> VARIANT {
    VARIANT::from(v)
}

pub struct MfVideoEncoder {
    transform: IMFTransform,
    /// The activation object the MFT came from; `ShutdownObject` on it is the documented way to
    /// release a hardware MFT (see `Drop`).
    activate: Option<IMFActivate>,
    event_gen: Option<IMFMediaEventGenerator>,
    codec_api: Option<ICodecAPI>,
    _dxgi_manager: Option<IMFDXGIDeviceManager>,
    cpu_copy: Option<CpuNv12Staging>,
    codec: CodecKind,
    backend_name: String,
    width: u32,
    height: u32,
    fps: u32,
    intra_refresh_active: bool,
    is_async: bool,
    provides_samples: bool,
    output_buf_size: u32,
    sample_duration_hns: i64,
    pts_hns: i64,
    frame_counter: u64,
    frames_since_idr: u64,
    pending_idr: bool,
    sent_first_idr: bool,
    cached_sps_pps: Vec<u8>,
    pending_need_input: usize,
}

struct CpuNv12Staging {
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
}

unsafe impl Send for MfVideoEncoder {}

impl MfVideoEncoder {
    pub fn new(d3d_device: &ID3D11Device, config: &EncoderConfig) -> anyhow::Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("MFStartup failed")?;
            if let Ok(mt) = d3d_device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }

            // Try requested codec HW MFT -> H.264 HW MFT -> H.264 SW MFT fallback
            let mut candidates = Vec::new();
            if config.codec == CodecKind::Hevc {
                candidates.push((CodecKind::Hevc, MFVideoFormat_HEVC, true));
            }
            candidates.push((CodecKind::H264, MFVideoFormat_H264, true));
            candidates.push((CodecKind::H264, MFVideoFormat_H264, false));

            let mut last_err = anyhow::anyhow!("no suitable Media Foundation encoder found");
            for (codec, subtype, hardware) in candidates {
                match Self::try_init(d3d_device, config, codec, subtype, hardware) {
                    Ok(enc) => return Ok(enc),
                    Err(e) => {
                        warn!(?codec, hardware, err = %e, "encoder candidate failed, trying fallback");
                        last_err = e;
                    }
                }
            }
            Err(last_err)
        }
    }

    unsafe fn try_init(
        d3d_device: &ID3D11Device,
        config: &EncoderConfig,
        codec: CodecKind,
        subtype: GUID,
        hardware: bool,
    ) -> anyhow::Result<Self> {
        let out_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: subtype,
        };
        let flags = if hardware {
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER
        } else {
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER
        };

        let mut pp_activate = std::ptr::null_mut();
        let mut count = 0u32;
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            None,
            Some(&out_info),
            &mut pp_activate,
            &mut count,
        )?;

        if count == 0 || pp_activate.is_null() {
            return Err(anyhow::anyhow!(
                "no MFT found for {:?} (hardware={hardware})",
                codec
            ));
        }

        let activates = std::slice::from_raw_parts_mut(pp_activate, count as usize);
        let mut last_err = anyhow::anyhow!("no MFT candidate succeeded");
        let mut built: Option<Self> = None;

        for slot in activates.iter() {
            if let Some(act) = slot.as_ref() {
                match Self::activate_one(act, d3d_device, config, codec, subtype, hardware) {
                    Ok(mut enc) => {
                        enc.activate = Some(act.clone());
                        built = Some(enc);
                        break;
                    }
                    Err(e) => {
                        let msg = format!("{e:#}");
                        warn!(?codec, hardware, err = %msg, "MFT candidate rejected config, trying next");
                        last_err = e;
                    }
                }
            }
        }

        for act in activates {
            std::ptr::drop_in_place(act);
        }
        CoTaskMemFree(Some(pp_activate as *const _));

        built.ok_or(last_err)
    }

    unsafe fn activate_one(
        activate: &IMFActivate,
        d3d_device: &ID3D11Device,
        config: &EncoderConfig,
        codec: CodecKind,
        subtype: GUID,
        hardware: bool,
    ) -> anyhow::Result<Self> {
        let transform: IMFTransform = activate.ActivateObject()?;
        let res = Self::activate_transform(
            &transform,
            d3d_device,
            config,
            codec,
            subtype,
            hardware,
        );
        if res.is_err() {
            drop(transform);
            let _ = activate.ShutdownObject();
        }
        res
    }

    unsafe fn build_output_type(
        config: &EncoderConfig,
        codec: CodecKind,
        subtype: GUID,
        fps: u32,
        include_profile: bool,
    ) -> anyhow::Result<IMFMediaType> {
        let out_type: IMFMediaType = MFCreateMediaType()?;
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        out_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        out_type.SetUINT32(&MF_MT_AVG_BITRATE, config.bitrate_bps)?;
        out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(config.width, config.height))?;
        out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))?;
        out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
        if include_profile {
            let profile = match codec {
                CodecKind::H264 => eAVEncH264VProfile_Main.0 as u32,
                CodecKind::Hevc => eAVEncH265VProfile_Main_420_8.0 as u32,
            };
            let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, profile);
        }
        Ok(out_type)
    }

    unsafe fn configure_media_types(
        transform: &IMFTransform,
        config: &EncoderConfig,
        codec: CodecKind,
        subtype: GUID,
    ) -> anyhow::Result<u32> {
        // Output type MUST be set before input type on MFT encoders; also fall back
        // from 120->60 Hz or omit profile if a hardware driver rejects it.
        let fps_candidates = if config.fps > 60 {
            vec![config.fps, 60]
        } else {
            vec![config.fps.max(30)]
        };
        let mut last_err = anyhow::anyhow!("SetOutputType/SetInputType not attempted");
        for try_fps in fps_candidates {
            for include_profile in [true, false] {
                let out_type =
                    Self::build_output_type(config, codec, subtype, try_fps, include_profile)?;
                if let Err(e) = transform
                    .SetOutputType(0, &out_type, 0)
                    .context("SetOutputType failed")
                {
                    last_err = e;
                    continue;
                }

                let in_type: IMFMediaType = MFCreateMediaType()?;
                in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(config.width, config.height))?;
                in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(try_fps, 1))?;
                in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
                match transform
                    .SetInputType(0, &in_type, 0)
                    .context("SetInputType failed")
                {
                    Ok(()) => return Ok(try_fps),
                    Err(e) => last_err = e,
                }
            }
        }
        Err(last_err)
    }

    unsafe fn activate_transform(
        transform: &IMFTransform,
        d3d_device: &ID3D11Device,
        config: &EncoderConfig,
        codec: CodecKind,
        subtype: GUID,
        hardware: bool,
    ) -> anyhow::Result<Self> {
        let attrs: IMFAttributes = transform.GetAttributes()?;
        let is_async = attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0;
        if is_async {
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
        }

        let mut dxgi_manager = None;
        if hardware {
            let mut reset_token = 0u32;
            let mut mgr: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut reset_token, &mut mgr)?;
            if let Some(mgr) = mgr {
                mgr.ResetDevice(d3d_device, reset_token)?;
                let mgr_raw = mgr.as_raw() as usize;
                let _ = transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr_raw);
                dxgi_manager = Some(mgr);
            }
        }

        let cpu_copy = if !hardware {
            let context = d3d_device.GetImmediateContext()?;
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: config.width,
                Height: config.height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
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
            d3d_device.CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
            Some(CpuNv12Staging {
                context,
                staging: staging.context("null CPU NV12 staging texture")?,
            })
        } else {
            None
        };

        // Negotiate output & input media types BEFORE applying ICodecAPI overrides:
        // Qualcomm/hardware MFTs reject SetOutputType with E_INVALIDARG if ICodecAPI
        // properties are written before media types are established.
        let active_fps = Self::configure_media_types(transform, config, codec, subtype)?;

        let codec_api: Option<ICodecAPI> = transform.cast().ok();
        // Clean zero-B-frame IPPP low-latency encoding (no GradualIntraRefresh or LTR):
        // GradualIntraRefresh + LTR breaks ForceKeyFrame on reconnect and causes DPB reference
        // corruption under rapid motion on Qualcomm Android hardware decoders.
        let intra_refresh_active = false;
        let ltr_active = false;
        if let Some(api) = &codec_api {
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &make_variant_bool(true));
            let _ = api.SetValue(&CODECAPI_AVEncCommonLowLatency, &make_variant_bool(true));
            let _ = api.SetValue(
                &CODECAPI_AVEncCommonRateControlMode,
                &make_variant_u32(eAVEncCommonRateControlMode_LowDelayVBR.0 as u32),
            );
            let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &make_variant_u32(0));
            let _ = api.SetValue(&CODECAPI_AVEncCommonQualityVsSpeed, &make_variant_u32(0));
            let _ = api.SetValue(
                &CODECAPI_AVEncCommonMeanBitRate,
                &make_variant_u32(config.bitrate_bps),
            );
            let max_bps = ((config.bitrate_bps as u64 * 125) / 100) as u32;
            let _ = api.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &make_variant_u32(max_bps));
            let vbv_bytes = ((config.bitrate_bps / 8) / active_fps.max(1))
                .saturating_mul(2)
                .clamp(65_536, 200_000);
            let _ = api.SetValue(&CODECAPI_AVEncCommonBufferSize, &make_variant_u32(vbv_bytes));

            let gop_frames = active_fps.saturating_mul(2).clamp(60, 240);
            let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &make_variant_u32(gop_frames));
            let _ = api.SetValue(
                &CODECAPI_AVEncVideoMaxKeyframeDistance,
                &make_variant_u32(gop_frames),
            );
        }

        let out_stream_info: MFT_OUTPUT_STREAM_INFO = transform.GetOutputStreamInfo(0)?;
        let provides_samples = (out_stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
        let output_buf_size = out_stream_info.cbSize.max(512 * 1024);

        transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

        let event_gen = if is_async {
            Some(transform.cast::<IMFMediaEventGenerator>()?)
        } else {
            None
        };

        let nvenc_tag = if hardware {
            probe_nvenc()
                .map(|n| format!(" [NVENC {}.{}]", n.max_api_major, n.max_api_minor))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let ir_tag = if intra_refresh_active {
            " (Intra-Refresh)"
        } else {
            ""
        };
        let backend_name = format!(
            "MF {} {:?}{}{}",
            if hardware { "Hardware" } else { "Software" },
            codec,
            ir_tag,
            nvenc_tag
        );
        info!(%backend_name, is_async, intra_refresh_active, ltr_active, width = config.width, height = config.height, fps = active_fps, "Media Foundation encoder initialized");

        Ok(Self {
            transform: transform.clone(),
            activate: None,
            event_gen,
            codec_api,
            _dxgi_manager: dxgi_manager,
            cpu_copy,
            codec,
            backend_name,
            width: config.width,
            height: config.height,
            fps: active_fps.max(1),
            intra_refresh_active,
            is_async,
            provides_samples,
            output_buf_size,
            sample_duration_hns: (10_000_000i64 / active_fps.max(1) as i64).max(1),
            pts_hns: 0,
            frame_counter: 0,
            frames_since_idr: 0,
            pending_idr: true,
            sent_first_idr: false,
            cached_sps_pps: Vec::new(),
            pending_need_input: 0,
        })
    }

    unsafe fn make_input_sample(&mut self, nv12_tex: &ID3D11Texture2D) -> anyhow::Result<IMFSample> {
        let sample: IMFSample = MFCreateSample()?;
        if let Some(cpu) = &self.cpu_copy {
            let w = self.width as usize;
            let h = self.height as usize;
            let total_bytes = w * h + (w * h) / 2;
            cpu.context.CopyResource(&cpu.staging, nv12_tex);
            let mut mapped = Default::default();
            cpu.context
                .Map(&cpu.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let buffer: IMFMediaBuffer = MFCreateMemoryBuffer(total_bytes as u32)?;
            let mut dst_ptr = std::ptr::null_mut();
            let res = buffer.Lock(&mut dst_ptr, None, None);
            if res.is_ok() {
                let src = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * (h + h / 2));
                let dst = std::slice::from_raw_parts_mut(dst_ptr, total_bytes);
                for y in 0..h {
                    dst[y * w..y * w + w].copy_from_slice(&src[y * pitch..y * pitch + w]);
                }
                let uv_dst = w * h;
                let uv_src = h * pitch;
                for y in 0..(h / 2) {
                    dst[uv_dst + y * w..uv_dst + y * w + w]
                        .copy_from_slice(&src[uv_src + y * pitch..uv_src + y * pitch + w]);
                }
                let _ = buffer.Unlock();
            }
            cpu.context.Unmap(&cpu.staging, 0);
            res?;
            buffer.SetCurrentLength(total_bytes as u32)?;
            sample.AddBuffer(&buffer)?;
        } else {
            let tex_unknown: windows::core::IUnknown = nv12_tex.cast()?;
            let buffer: IMFMediaBuffer =
                MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &tex_unknown, 0, false)?;
            let max_len = buffer.GetMaxLength().unwrap_or(0);
            if max_len > 0 {
                let _ = buffer.SetCurrentLength(max_len);
            }
            sample.AddBuffer(&buffer)?;
        }
        sample.SetSampleTime(self.pts_hns)?;
        sample.SetSampleDuration(self.sample_duration_hns)?;
        self.pts_hns += self.sample_duration_hns;
        Ok(sample)
    }

    unsafe fn drain_output(&mut self, start: Instant) -> anyhow::Result<Option<EncodedPacket>> {
        let mut out_buf = MFT_OUTPUT_DATA_BUFFER::default();
        if !self.provides_samples {
            let sample: IMFSample = MFCreateSample()?;
            let mem_buf: IMFMediaBuffer = MFCreateAlignedMemoryBuffer(self.output_buf_size, 16)?;
            sample.AddBuffer(&mem_buf)?;
            out_buf.pSample = std::mem::ManuallyDrop::new(Some(sample));
        }

        let mut status = 0u32;
        match self.transform.ProcessOutput(0, std::slice::from_mut(&mut out_buf), &mut status) {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                let _ = std::mem::ManuallyDrop::into_inner(out_buf.pSample);
                return Ok(None);
            }
            Err(e) => {
                let _ = std::mem::ManuallyDrop::into_inner(out_buf.pSample);
                return Err(e.into());
            }
        }

        let sample = std::mem::ManuallyDrop::into_inner(out_buf.pSample)
            .context("MFT ProcessOutput returned null sample")?;
        let contiguous = sample.ConvertToContiguousBuffer()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        contiguous.Lock(&mut ptr, None, Some(&mut len))?;
        let raw_bytes = std::slice::from_raw_parts(ptr, len as usize).to_vec();
        contiguous.Unlock()?;

        let is_hevc = self.codec == CodecKind::Hevc;
        let mut patched = patch_annex_b_low_latency(&raw_bytes, is_hevc);
        let (is_idr, mut has_config) = inspect_annex_b(&patched, is_hevc);
        if has_config {
            self.cached_sps_pps = extract_config_nals(&patched, is_hevc);
        } else if is_idr && !self.cached_sps_pps.is_empty() {
            let mut combined = Vec::with_capacity(self.cached_sps_pps.len() + patched.len());
            combined.extend_from_slice(&self.cached_sps_pps);
            combined.extend_from_slice(&patched);
            patched = combined;
            has_config = true;
        }

        if is_idr {
            self.pending_idr = false;
            self.sent_first_idr = true;
            self.frames_since_idr = 0;
        } else {
            if !self.sent_first_idr {
                self.pending_idr = true;
                return Ok(None);
            }
            self.frames_since_idr += 1;
        }

        self.frame_counter += 1;
        Ok(Some(EncodedPacket {
            data: patched,
            codec: self.codec,
            is_idr,
            has_codec_config: has_config,
            encode_us: start.elapsed().as_micros() as u32,
        }))
    }
}

/// Shuts the MFT down before its COM references go away.
///
/// Hardware MFTs (the Qualcomm HEVC encoder in particular) are asynchronous: they keep work items
/// on Media Foundation's work queues (RTWorkQ). Releasing the transform without stopping it let
/// a queued item run against freed encoder state a few seconds later, which crashed the PC app
/// (access violation on an RTWorkQ thread inside qcvidencarm64xmfthevc8380.dll) after a reconnect
/// or picture rebuild. The documented teardown is: flush, end the stream, detach the D3D
/// manager, IMFShutdown::Shutdown, then IMFActivate::ShutdownObject.
impl Drop for MfVideoEncoder {
    fn drop(&mut self) {
        unsafe {
            let t = &self.transform;
            let _ = t.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = t.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if self._dxgi_manager.is_some() {
                let _ = t.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0);
            }
            if let Ok(shutdown) = t.cast::<IMFShutdown>() {
                let _ = shutdown.Shutdown();
            }
            self.event_gen = None;
            self.codec_api = None;
            if let Some(act) = self.activate.take() {
                let _ = act.ShutdownObject();
            }
        }
        debug!(backend = %self.backend_name, "encoder shut down");
    }
}

impl VideoEncoder for MfVideoEncoder {
    fn codec(&self) -> CodecKind {
        self.codec
    }

    fn backend_name(&self) -> &str {
        &self.backend_name
    }

    fn supports_intra_refresh(&self) -> bool {
        self.intra_refresh_active
    }

    fn encode_texture(
        &mut self,
        nv12_tex: &ID3D11Texture2D,
        force_idr: bool,
    ) -> anyhow::Result<Vec<EncodedPacket>> {
        let start = Instant::now();
        let periodic_idr = self.sent_first_idr
            && self.frames_since_idr >= (self.fps as u64).saturating_mul(2).max(60);
        if force_idr || !self.sent_first_idr || periodic_idr {
            self.pending_idr = true;
        }

        let mut outputs = Vec::new();
        unsafe {
            let sample = self.make_input_sample(nv12_tex)?;

            if self.is_async {
                let eg = self.event_gen.as_ref().context("missing event gen")?.clone();

                // Drain ALL immediately available events without ever overwriting or dropping output packets!
                for _ in 0..32 {
                    match eg.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1)) {
                        Ok(ev) => {
                            let ev_type = ev.GetType()?;
                            if ev_type == METransformNeedInput.0 as u32 {
                                self.pending_need_input += 1;
                            } else if ev_type == METransformHaveOutput.0 as u32 {
                                if let Some(pkt) = self.drain_output(start)? {
                                    outputs.push(pkt);
                                }
                            } else {
                                debug!(ev_type, "ignoring async MFT event");
                            }
                        }
                        Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                        Err(e) => return Err(e.into()),
                    }
                }

                // Wait briefly (up to 25 ms) if encoder hasn't requested input yet
                if self.pending_need_input == 0 && outputs.is_empty() {
                    for _ in 0..25 {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        match eg.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1)) {
                            Ok(ev) => {
                                let ev_type = ev.GetType()?;
                                if ev_type == METransformNeedInput.0 as u32 {
                                    self.pending_need_input += 1;
                                    break;
                                } else if ev_type == METransformHaveOutput.0 as u32 {
                                    if let Some(pkt) = self.drain_output(start)? {
                                        outputs.push(pkt);
                                        break;
                                    }
                                }
                            }
                            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => continue,
                            Err(e) => return Err(e.into()),
                        }
                    }
                }

                if self.pending_need_input == 0 {
                    return Ok(outputs);
                }

                if self.pending_idr {
                    if let Some(api) = &self.codec_api {
                        let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &make_variant_u32(1));
                    }
                }

                self.transform.ProcessInput(0, &sample, 0)?;
                self.pending_need_input -= 1;

                // Poll briefly (up to 15 ms) for encoded output without blocking indefinitely
                if outputs.is_empty() {
                    for _ in 0..15 {
                        match eg.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1)) {
                            Ok(ev) => {
                                let ev_type = ev.GetType()?;
                                if ev_type == METransformHaveOutput.0 as u32 {
                                    if let Some(pkt) = self.drain_output(start)? {
                                        outputs.push(pkt);
                                    }
                                    // Drain any additional immediately queued outputs too
                                    while let Ok(ev2) = eg.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1)) {
                                        let t2 = ev2.GetType()?;
                                        if t2 == METransformHaveOutput.0 as u32 {
                                            if let Some(pkt2) = self.drain_output(start)? {
                                                outputs.push(pkt2);
                                            }
                                        } else if t2 == METransformNeedInput.0 as u32 {
                                            self.pending_need_input += 1;
                                        }
                                    }
                                    break;
                                } else if ev_type == METransformNeedInput.0 as u32 {
                                    self.pending_need_input += 1;
                                    break;
                                } else {
                                    debug!(ev_type, "ignoring async MFT post-input event");
                                }
                            }
                            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                            }
                            Err(e) => return Err(e.into()),
                        }
                    }
                }
                Ok(outputs)
            } else {
                if self.pending_idr {
                    if let Some(api) = &self.codec_api {
                        let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &make_variant_u32(1));
                    }
                }
                self.transform.ProcessInput(0, &sample, 0)?;
                while let Some(pkt) = self.drain_output(start)? {
                    outputs.push(pkt);
                }
                Ok(outputs)
            }
        }
    }

    fn set_bitrate(&mut self, bitrate_bps: u32) -> anyhow::Result<()> {
        unsafe {
            if let Some(api) = &self.codec_api {
                api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &make_variant_u32(bitrate_bps))?;
                let max_bps = ((bitrate_bps as u64 * 125) / 100) as u32;
                let _ = api.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &make_variant_u32(max_bps));
                let vbv_bytes = ((bitrate_bps / 8) / self.fps.max(1))
                    .saturating_mul(2)
                    .clamp(65_536, 200_000);
                let _ = api.SetValue(&CODECAPI_AVEncCommonBufferSize, &make_variant_u32(vbv_bytes));
            }
            Ok(())
        }
    }

    fn invalidate_ref_frame(&mut self) -> anyhow::Result<()> {
        self.pending_idr = true;
        unsafe {
            if let Some(api) = &self.codec_api {
                let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &make_variant_u32(1));
            }
            Ok(())
        }
    }
}

fn inspect_annex_b(data: &[u8], is_hevc: bool) -> (bool, bool) {
    let mut is_idr = false;
    let mut has_config = false;
    let mut i = 0usize;
    while i + 4 < data.len() {
        let sc_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1 {
            4
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            3
        } else {
            i += 1;
            continue;
        };
        let nal = data[i + sc_len];
        if is_hevc {
            let ntype = (nal >> 1) & 0x3F;
            if matches!(ntype, 32 | 33 | 34) {
                has_config = true;
            }
            if matches!(ntype, 19 | 20 | 21) {
                is_idr = true;
            }
        } else {
            let ntype = nal & 0x1F;
            if matches!(ntype, 7 | 8) {
                has_config = true;
            }
            if ntype == 5 {
                is_idr = true;
            }
        }
        i += sc_len + 1;
    }
    (is_idr, has_config)
}

fn extract_config_nals(data: &[u8], is_hevc: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut i = 0usize;
    while i + 3 < data.len() {
        if i + 4 <= data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            starts.push((i, 4));
            i += 4;
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    for idx in 0..starts.len() {
        let (s, sc) = starts[idx];
        let end = if idx + 1 < starts.len() {
            starts[idx + 1].0
        } else {
            data.len()
        };
        let nal = data[s + sc];
        let keep = if is_hevc {
            matches!((nal >> 1) & 0x3F, 32..=34)
        } else {
            matches!(nal & 0x1F, 7 | 8)
        };
        if keep {
            out.extend_from_slice(&data[s..end]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, D3D11_BIND_RENDER_TARGET, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11_USAGE_DEFAULT,
    };

    #[test]
    fn annex_b_inspector_detects_h264_and_hevc_nals() {
        let h264_idr = [
            0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1, 0x65, 0x88,
        ];
        assert_eq!(inspect_annex_b(&h264_idr, false), (true, true));
        assert!(!extract_config_nals(&h264_idr, false).is_empty());

        let hevc_idr = [
            0, 0, 0, 1, 0x40, 0x01, 0, 0, 0, 1, 0x42, 0x01, 0, 0, 0, 1, 0x26, 0x01,
        ];
        assert_eq!(inspect_annex_b(&hevc_idr, true), (true, true));
        assert!(!extract_config_nals(&hevc_idr, true).is_empty());
    }

    #[test]
    fn encodes_live_nv12_frames_via_best_encoder() {
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .expect("D3D11CreateDevice");
            let device = device.unwrap();

            let desc = D3D11_TEXTURE2D_DESC {
                Width: 2560,
                Height: 1600,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            device
                .CreateTexture2D(&desc, None, Some(&mut tex))
                .expect("CreateTexture2D NV12");
            let tex = tex.unwrap();

            for codec in [CodecKind::Hevc, CodecKind::H264] {
                let cfg = EncoderConfig {
                    width: 2560,
                    height: 1600,
                    fps: 120,
                    bitrate_bps: 18_000_000,
                    codec,
                };
                let mut enc = MfVideoEncoder::new(&device, &cfg).expect("MfVideoEncoder::new");
                assert!(
                    enc.backend_name().contains("Hardware"),
                    "expected hardware encoder fallback/selection, got {}",
                    enc.backend_name()
                );

                let mut packets = Vec::new();
                for f in 0..8 {
                    let batch = enc
                        .encode_texture(&tex, f == 0 || f == 5)
                        .expect("encode_texture");
                    packets.extend(batch);
                }
                assert!(
                    !packets.is_empty(),
                    "encoder {:?} produced zero packets over 8 frames",
                    codec
                );
                assert!(
                    packets[0].is_idr && packets[0].has_codec_config && !packets[0].data.is_empty(),
                    "encoder {:?} first packet must be IDR+config",
                    codec
                );
            }
        }
    }
}
