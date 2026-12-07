use crate::vproc::Nv12Converter;
use crate::{CaptureEvent, CursorShapeData, CursorUpdate};
use anyhow::Context;
use std::time::Instant;
use tracing::{debug, info, warn};
use ultra_proto::packet::fnv1a_shape_id;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput1, IDXGIOutput5, IDXGIOutputDuplication,
    IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR,
    DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, OpenInputDesktop, SetThreadDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS,
};
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

pub struct DxgiDuplicator {
    pub d3d_device: ID3D11Device,
    pub d3d_context: ID3D11DeviceContext,
    adapter_index: u32,
    output_index: u32,
    /// GDI name of the captured output (e.g. `\\.\DISPLAY3`), to detect index reshuffles.
    output_name: String,
    duplication: Option<IDXGIOutputDuplication>,
    vproc: Nv12Converter,
    pub src_width: u32,
    pub src_height: u32,
    pub out_width: u32,
    pub out_height: u32,
    epoch: Instant,
    shape_buf: Vec<u8>,
    last_shape_id: u16,
    last_shape: Option<CursorShapeData>,
    sent_initial_frame: bool,
    last_nv12: Option<ID3D11Texture2D>,
}

impl DxgiDuplicator {
    fn bind_thread_to_input_desktop() {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // The session thread that owns the duplicator also injects pen/touch/mouse input, and
            // InjectSyntheticPointerInput / SendInput fail with E_ACCESSDENIED unless the thread's
            // desktop handle has DESKTOP_JOURNALPLAYBACK. Ask for every desktop right (0x01FF:
            // read/write objects, create window/menu, hooks, journal record/playback, enumerate,
            // switch) and fall back to the read-only set if that is refused.
            const DESKTOP_ALL_RIGHTS: u32 = 0x01FF;
            const DESKTOP_READ_SWITCH: u32 = 0x0001 | 0x0100;
            let opened = OpenInputDesktop(
                DESKTOP_CONTROL_FLAGS(0),
                false,
                DESKTOP_ACCESS_FLAGS(DESKTOP_ALL_RIGHTS),
            )
            .or_else(|_| {
                OpenInputDesktop(
                    DESKTOP_CONTROL_FLAGS(0),
                    false,
                    DESKTOP_ACCESS_FLAGS(DESKTOP_READ_SWITCH),
                )
            });
            if let Ok(hdesk) = opened {
                if let Err(e) = SetThreadDesktop(hdesk) {
                    debug!(err = %e, "SetThreadDesktop skipped or failed");
                }
                let _ = CloseDesktop(hdesk);
            }
        }
    }

    /// Right after a topology or mode change (Extend onto a dummy plug, resolution switch) DXGI
    /// briefly refuses duplication with E_ACCESSDENIED / NOT_CURRENTLY_AVAILABLE / UNSUPPORTED;
    /// retry for up to ~3 s before giving up.
    unsafe fn duplicate_output_for(
        output: &windows::Win32::Graphics::Dxgi::IDXGIOutput,
        d3d_device: &ID3D11Device,
    ) -> anyhow::Result<IDXGIOutputDuplication> {
        use windows::Win32::Foundation::E_ACCESSDENIED;
        use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_NOT_CURRENTLY_AVAILABLE, DXGI_ERROR_UNSUPPORTED};
        let deadline = Instant::now() + std::time::Duration::from_millis(3000);
        let mut attempt = 0u32;
        loop {
            match Self::duplicate_output_once(output, d3d_device) {
                Ok(dup) => {
                    if attempt > 0 {
                        info!(attempt, "DXGI duplication succeeded after retry");
                    }
                    return Ok(dup);
                }
                Err(e) => {
                    let transient = e
                        .downcast_ref::<windows::core::Error>()
                        .map(|w| {
                            let c = w.code();
                            c == E_ACCESSDENIED
                                || c == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
                                || c == DXGI_ERROR_UNSUPPORTED
                        })
                        .unwrap_or(false);
                    if !transient || Instant::now() >= deadline {
                        return Err(e).context("IDXGIOutput1::DuplicateOutput failed");
                    }
                    attempt += 1;
                    debug!(attempt, err = %e, "duplication not available yet; retrying");
                    Self::bind_thread_to_input_desktop();
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
        }
    }

    unsafe fn duplicate_output_once(
        output: &windows::Win32::Graphics::Dxgi::IDXGIOutput,
        d3d_device: &ID3D11Device,
    ) -> anyhow::Result<IDXGIOutputDuplication> {
        if let Ok(output5) = output.cast::<IDXGIOutput5>() {
            let fmts = [
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                DXGI_FORMAT_R10G10B10A2_UNORM,
            ];
            match output5.DuplicateOutput1(d3d_device, 0, &fmts) {
                Ok(dup) => return Ok(dup),
                Err(e) => {
                    debug!(err = %e, "DuplicateOutput1 unavailable, falling back to DuplicateOutput");
                }
            }
        }
        let output1: IDXGIOutput1 = output.cast()?;
        Ok(output1.DuplicateOutput(d3d_device)?)
    }

    pub fn new(
        adapter_index: u32,
        output_index: u32,
        target_width: u32,
        target_height: u32,
    ) -> anyhow::Result<Self> {
        Self::bind_thread_to_input_desktop();
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let adapter = factory
                .EnumAdapters1(adapter_index)
                .context("DXGI adapter not found")?;

            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let levels = [D3D_FEATURE_LEVEL_11_0];
            let primary_flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            if D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                primary_flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .is_err()
            {
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .context("D3D11CreateDevice failed")?;
            }

            let d3d_device = device.context("null ID3D11Device")?;
            let d3d_context = context.context("null ID3D11DeviceContext")?;

            if let Ok(mt) = d3d_device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }

            let output = adapter
                .EnumOutputs(output_index)
                .context("DXGI output not found")?;
            let desc = output.GetDesc()?;
            let src_width = (desc.DesktopCoordinates.right - desc.DesktopCoordinates.left).max(2) as u32;
            let src_height = (desc.DesktopCoordinates.bottom - desc.DesktopCoordinates.top).max(2) as u32;
            let output_name = wide_to_string(&desc.DeviceName);

            // Scale down (never up) with the source aspect preserved; the client letterboxes.
            let (out_width, out_height) = fit_output_size(src_width, src_height, target_width, target_height);

            let duplication = Self::duplicate_output_for(&output, &d3d_device)?;

            let vproc = Nv12Converter::new(
                d3d_device.clone(),
                d3d_context.clone(),
                src_width,
                src_height,
                out_width,
                out_height,
            )?;

            info!(
                adapter_index,
                output_index, src_width, src_height, out_width, out_height, "DXGI duplication ready"
            );

            Ok(Self {
                d3d_device,
                d3d_context,
                adapter_index,
                output_index,
                output_name,
                duplication: Some(duplication),
                vproc,
                src_width,
                src_height,
                out_width,
                out_height,
                epoch: Instant::now(),
                shape_buf: Vec::new(),
                last_shape_id: 0,
                last_shape: None,
                sent_initial_frame: false,
                last_nv12: None,
            })
        }
    }

    pub fn latest_cursor_shape(&self) -> Option<CursorShapeData> {
        self.last_shape.clone()
    }

    /// Microseconds on the capture clock (the same clock as captured frames' timestamps).
    pub fn clock_us(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    pub fn cached_nv12(&self) -> Option<ID3D11Texture2D> {
        self.last_nv12.clone()
    }

    pub fn reacquire(&mut self) -> anyhow::Result<()> {
        Self::bind_thread_to_input_desktop();
        unsafe {
            self.duplication = None;
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let adapter = factory.EnumAdapters1(self.adapter_index)?;
            let output = adapter.EnumOutputs(self.output_index)?;
            // After a topology or mode change the same indices can point at another monitor, or
            // the monitor can have a new size the converter was not built for. Both need a full
            // pipeline rebuild (the session re-resolves the output by name), not a silent reuse.
            let desc = output.GetDesc()?;
            let name = wide_to_string(&desc.DeviceName);
            let w = (desc.DesktopCoordinates.right - desc.DesktopCoordinates.left).max(2) as u32;
            let h = (desc.DesktopCoordinates.bottom - desc.DesktopCoordinates.top).max(2) as u32;
            if !name.eq_ignore_ascii_case(&self.output_name) || (w, h) != (self.src_width, self.src_height) {
                anyhow::bail!(
                    "captured output changed ({} {}x{} -> {name} {w}x{h}); pipeline must be rebuilt",
                    self.output_name,
                    self.src_width,
                    self.src_height
                );
            }
            let dup = Self::duplicate_output_for(&output, &self.d3d_device)?;
            self.duplication = Some(dup);
            debug!("re-acquired DXGI OutputDuplication");
            Ok(())
        }
    }

    pub fn acquire_frame(&mut self, timeout_ms: u32) -> anyhow::Result<CaptureEvent> {
        let start = Instant::now();
        let timestamp_us = self.epoch.elapsed().as_micros() as u64;

        let dup = match &self.duplication {
            Some(d) => d.clone(),
            None => {
                self.reacquire()?;
                self.duplication.clone().context("no duplication")?
            }
        };

        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;

            match dup.AcquireNextFrame(timeout_ms, &mut info, &mut resource) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    return Ok(CaptureEvent::Timeout);
                }
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                    warn!("DXGI_ERROR_ACCESS_LOST — re-acquiring duplication");
                    drop(dup);
                    if let Err(e) = self.reacquire() {
                        if e.to_string().contains("pipeline must be rebuilt") {
                            return Err(e);
                        }
                    }
                    return Ok(CaptureEvent::Timeout);
                }
                Err(e) => return Err(e.into()),
            }

            let mut new_shape: Option<CursorShapeData> = None;
            if info.PointerShapeBufferSize > 0 {
                self.shape_buf.resize(info.PointerShapeBufferSize as usize, 0);
                let mut req_size = 0u32;
                let mut shape_info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
                if dup
                    .GetFramePointerShape(
                        self.shape_buf.len() as u32,
                        self.shape_buf.as_mut_ptr() as *mut _,
                        &mut req_size,
                        &mut shape_info,
                    )
                    .is_ok()
                {
                    let buf_slice = &self.shape_buf[..(req_size as usize).min(self.shape_buf.len())];
                    if let Some((w, h, rgba)) = convert_dxgi_pointer_shape(
                        shape_info.Type,
                        shape_info.Width,
                        shape_info.Height,
                        shape_info.Pitch,
                        buf_slice,
                    ) {
                        let hx = shape_info.HotSpot.x.max(0).min(w as i32 - 1) as u16;
                        let hy = shape_info.HotSpot.y.max(0).min(h as i32 - 1) as u16;
                        let sid = fnv1a_shape_id(w, h, hx, hy, &rgba);
                        if sid != self.last_shape_id {
                            self.last_shape_id = sid;
                            let shape_data = CursorShapeData {
                                shape_id: sid,
                                width: w,
                                height: h,
                                hotspot_x: hx,
                                hotspot_y: hy,
                                rgba,
                            };
                            self.last_shape = Some(shape_data.clone());
                            new_shape = Some(shape_data);
                        }
                    }
                }
            }

            let cursor = if info.LastMouseUpdateTime != 0 || new_shape.is_some() {
                let norm_x = ((info.PointerPosition.Position.x.max(0) as u64 * 65535)
                    / self.src_width.max(1) as u64)
                    .min(65535) as u16;
                let norm_y = ((info.PointerPosition.Position.y.max(0) as u64 * 65535)
                    / self.src_height.max(1) as u64)
                    .min(65535) as u16;
                Some(CursorUpdate {
                    norm_x,
                    norm_y,
                    visible: info.PointerPosition.Visible.as_bool(),
                    shape_id: self.last_shape_id,
                    shape: new_shape,
                })
            } else {
                None
            };

            if info.AccumulatedFrames == 0 && (self.sent_initial_frame || resource.is_none()) {
                let _ = dup.ReleaseFrame();
                if let Some(c) = cursor {
                    return Ok(CaptureEvent::CursorOnly {
                        cursor: c,
                        timestamp_us,
                    });
                }
                return Ok(CaptureEvent::Timeout);
            }

            let res = resource.context("missing DXGI resource")?;
            let src_tex: ID3D11Texture2D = res.cast()?;
            let mut desc = Default::default();
            src_tex.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                debug!(format = desc.Format.0, "unexpected DXGI surface format");
            }

            let nv12_tex = self.vproc.convert_to_nv12(&src_tex)?;
            self.sent_initial_frame = true;
            self.last_nv12 = Some(nv12_tex.clone());
            let _ = dup.ReleaseFrame();

            Ok(CaptureEvent::Frame {
                nv12_texture: nv12_tex,
                timestamp_us,
                capture_us: start.elapsed().as_micros() as u32,
                dirty_rects: info.TotalMetadataBufferSize as usize,
                cursor,
            })
        }
    }
}

/// Encoder output size for a `src` desktop streamed to a client that asked for `target`:
/// the largest size with the source's aspect ratio that fits inside `target`, never larger than
/// the source, rounded to even values for NV12 encoders.
pub fn fit_output_size(src_w: u32, src_h: u32, target_w: u32, target_h: u32) -> (u32, u32) {
    let (sw, sh) = (src_w.max(2) as f64, src_h.max(2) as f64);
    let (tw, th) = (target_w.max(320) as f64, target_h.max(240) as f64);
    let scale = (tw / sw).min(th / sh).min(1.0);
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (even(sw * scale), even(sh * scale))
}

pub fn convert_dxgi_pointer_shape(
    shape_type: u32,
    width: u32,
    height: u32,
    pitch: u32,
    src: &[u8],
) -> Option<(u16, u16, Vec<u8>)> {
    if width == 0 || height == 0 || width > 256 || height > 512 {
        return None;
    }
    if shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32 {
        let actual_h = (height / 2).max(1);
        let half_bytes = actual_h as usize * pitch as usize;
        if src.len() < half_bytes * 2 {
            return None;
        }
        let and_mask = &src[..half_bytes];
        let xor_mask = &src[half_bytes..half_bytes * 2];
        let mut rgba = vec![0u8; width as usize * actual_h as usize * 4];
        for y in 0..actual_h as usize {
            for x in 0..width as usize {
                let byte_idx = y * pitch as usize + (x / 8);
                let bit_mask = 0x80u8 >> (x % 8);
                let and_bit = (and_mask[byte_idx] & bit_mask) != 0;
                let xor_bit = (xor_mask[byte_idx] & bit_mask) != 0;
                let off = (y * width as usize + x) * 4;
                match (and_bit, xor_bit) {
                    (false, false) => rgba[off..off + 4].copy_from_slice(&[0, 0, 0, 255]),
                    (false, true) | (true, true) => {
                        rgba[off..off + 4].copy_from_slice(&[255, 255, 255, 255])
                    }
                    (true, false) => rgba[off..off + 4].copy_from_slice(&[0, 0, 0, 0]),
                }
            }
        }
        return Some((width as u16, actual_h as u16, rgba));
    }

    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let is_masked = shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32;
    if shape_type != DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 as u32 && !is_masked {
        return None;
    }
    for y in 0..height as usize {
        for x in 0..width as usize {
            let s_off = y * pitch as usize + x * 4;
            if s_off + 4 > src.len() {
                return None;
            }
            let b = src[s_off];
            let g = src[s_off + 1];
            let r = src[s_off + 2];
            let a = src[s_off + 3];
            let d_off = (y * width as usize + x) * 4;
            if is_masked {
                if a == 0 || (r | g | b) != 0 {
                    rgba[d_off..d_off + 4].copy_from_slice(&[r, g, b, 255]);
                } else {
                    rgba[d_off..d_off + 4].copy_from_slice(&[0, 0, 0, 0]);
                }
            } else {
                rgba[d_off..d_off + 4].copy_from_slice(&[r, g, b, a]);
            }
        }
    }
    Some((width as u16, height as u16, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_size_keeps_source_aspect() {
        // 4K dummy to a 2560x1600 tablet: 16:9 kept, not squashed to 16:10.
        assert_eq!(fit_output_size(3840, 2160, 2560, 1600), (2560, 1440));
        // 2880x1620 laptop panel mirrored.
        assert_eq!(fit_output_size(2880, 1620, 2560, 1600), (2560, 1440));
        // Smaller source is never upscaled.
        assert_eq!(fit_output_size(1920, 1080, 2560, 1600), (1920, 1080));
        // Exact match.
        assert_eq!(fit_output_size(2560, 1600, 2560, 1600), (2560, 1600));
        // Odd sizes become even.
        assert_eq!(fit_output_size(1366, 768, 1365, 767).0 % 2, 0);
    }

    #[test]
    fn converts_monochrome_and_color_dxgi_shapes() {
        // 2x2 monochrome cursor => height=4 (2 AND rows + 2 XOR rows), pitch=1
        // Row 0: AND=00, XOR=80 => pixel(0,0)=white, pixel(1,0)=black
        // Row 1: AND=C0, XOR=00 => both transparent
        let mono = [0x00u8, 0xC0u8, 0x80u8, 0x00u8];
        let (w, h, rgba) = convert_dxgi_pointer_shape(
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32,
            2,
            4,
            1,
            &mono,
        )
        .unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&rgba[4..8], &[0, 0, 0, 255]);
        assert_eq!(&rgba[8..12], &[0, 0, 0, 0]);

        // 1x1 BGRA -> RGBA
        let bgra = [10u8, 20, 30, 255];
        let (cw, ch, crgba) = convert_dxgi_pointer_shape(
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 as u32,
            1,
            1,
            4,
            &bgra,
        )
        .unwrap();
        assert_eq!((cw, ch), (1, 1));
        assert_eq!(crgba, vec![30, 20, 10, 255]);
    }

    #[test]
    fn probes_live_monitors_and_dxgi() {
        let mons = crate::enumerate_monitors().unwrap_or_default();
        if let Some(m) = mons.first() {
            match DxgiDuplicator::new(m.adapter_index, m.output_index, 1920, 1080) {
                Ok(dup) => {
                    let _ = dup.vproc.has_gpu_vproc();
                }
                Err(e) if format!("{e:#}").contains("0x80070005") => {
                    // Sandboxed/non-interactive desktop sessions deny DXGI Desktop Duplication.
                }
                Err(e) => panic!("DxgiDuplicator::new failed: {e:#}"),
            }
        }
    }
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}
