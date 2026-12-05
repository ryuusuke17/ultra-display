pub mod mf_encoder;
pub mod nvenc_probe;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecKind {
    Hevc,
    H264,
}

#[derive(Debug, Clone)]
pub struct EncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub codec: CodecKind,
}

#[derive(Debug, Clone)]
pub struct EncodedPacket {
    pub data: Vec<u8>,
    pub codec: CodecKind,
    pub is_idr: bool,
    pub has_codec_config: bool,
    pub encode_us: u32,
}

pub trait VideoEncoder: Send {
    fn codec(&self) -> CodecKind;
    fn backend_name(&self) -> &str;
    fn supports_intra_refresh(&self) -> bool {
        false
    }
    fn encode_texture(
        &mut self,
        nv12_tex: &ID3D11Texture2D,
        force_idr: bool,
    ) -> anyhow::Result<Vec<EncodedPacket>>;
    fn set_bitrate(&mut self, bitrate_bps: u32) -> anyhow::Result<()>;
    fn invalidate_ref_frame(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

pub fn create_best_encoder(
    d3d_device: &ID3D11Device,
    config: &EncoderConfig,
) -> anyhow::Result<Box<dyn VideoEncoder>> {
    let enc = mf_encoder::MfVideoEncoder::new(d3d_device, config)?;
    Ok(Box::new(enc))
}
