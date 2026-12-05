pub mod duplicator;
pub mod vproc;

use serde::{Deserialize, Serialize};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub adapter_index: u32,
    pub output_index: u32,
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Debug, Clone)]
pub struct CursorShapeData {
    pub shape_id: u16,
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct CursorUpdate {
    pub norm_x: u16,
    pub norm_y: u16,
    pub visible: bool,
    pub shape_id: u16,
    pub shape: Option<CursorShapeData>,
}

pub enum CaptureEvent {
    Frame {
        nv12_texture: ID3D11Texture2D,
        timestamp_us: u64,
        capture_us: u32,
        dirty_rects: usize,
        cursor: Option<CursorUpdate>,
    },
    CursorOnly {
        cursor: CursorUpdate,
        timestamp_us: u64,
    },
    Timeout,
}

pub fn enumerate_monitors() -> anyhow::Result<Vec<MonitorInfo>> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut monitors = Vec::new();
        let mut global_idx = 0usize;
        let mut adapter_idx = 0u32;

        while let Ok(adapter) = factory.EnumAdapters1(adapter_idx) {
            let mut output_idx = 0u32;
            while let Ok(output) = adapter.EnumOutputs(output_idx) {
                let desc = output.GetDesc()?;
                let raw_name = String::from_utf16_lossy(
                    &desc.DeviceName[..desc
                        .DeviceName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.DeviceName.len())],
                );
                let rect = desc.DesktopCoordinates;
                let width = (rect.right - rect.left).max(0) as u32;
                let height = (rect.bottom - rect.top).max(0) as u32;
                let primary = rect.left == 0 && rect.top == 0;
                if desc.AttachedToDesktop.as_bool() && width > 0 && height > 0 {
                    monitors.push(MonitorInfo {
                        index: global_idx,
                        adapter_index: adapter_idx,
                        output_index: output_idx,
                        name: raw_name,
                        left: rect.left,
                        top: rect.top,
                        width,
                        height,
                        primary,
                    });
                    global_idx += 1;
                }
                output_idx += 1;
            }
            adapter_idx += 1;
        }
        let _ = IDXGIAdapter1::IID;
        let _ = IDXGIOutput::IID;
        Ok(monitors)
    }
}
