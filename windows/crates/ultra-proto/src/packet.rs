use crate::{HEADER_SIZE, MAGIC_VER, VIDEO_SHARD_SUBHEADER_SIZE};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("packet too short: expected at least {expected} bytes, got {actual}")]
    TooShort { expected: usize, actual: usize },
    #[error("invalid magic/version: 0x{0:04X}")]
    InvalidMagic(u16),
    #[error("unknown message type: 0x{0:02X}")]
    UnknownMsgType(u8),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid touch contact count: {0}")]
    InvalidCount(u8),
    #[error("invalid cursor shape payload")]
    InvalidCursorShape,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgType {
    VideoShard = 0x01,
    CursorPos = 0x02,
    CursorShape = 0x03,
    PenInput = 0x04,
    TouchInput = 0x05,
    FeedbackTelemetry = 0x06,
    ControlHandshake = 0x07,
    Ping = 0x08,
    Pong = 0x09,
    RelativeInput = 0x0A,
}

impl TryFrom<u8> for MsgType {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        match v {
            0x01 => Ok(Self::VideoShard),
            0x02 => Ok(Self::CursorPos),
            0x03 => Ok(Self::CursorShape),
            0x04 => Ok(Self::PenInput),
            0x05 => Ok(Self::TouchInput),
            0x06 => Ok(Self::FeedbackTelemetry),
            0x07 => Ok(Self::ControlHandshake),
            0x08 => Ok(Self::Ping),
            0x09 => Ok(Self::Pong),
            0x0A => Ok(Self::RelativeInput),
            other => Err(ProtoError::UnknownMsgType(other)),
        }
    }
}

pub mod flags {
    pub const IDR: u8 = 1 << 0;
    pub const CODEC_CONFIG: u8 = 1 << 1;
    pub const ENCRYPTED: u8 = 1 << 2;
    pub const PARITY_SHARD: u8 = 1 << 3;
    pub const PRIORITY: u8 = 1 << 4;
    pub const CODEC_HEVC: u8 = 1 << 5;
}

pub mod pen_flags {
    pub const INRANGE: u16 = 1 << 0;
    pub const INCONTACT: u16 = 1 << 1;
    pub const DOWN: u16 = 1 << 2;
    pub const UP: u16 = 1 << 3;
    pub const ERASER: u16 = 1 << 4;
    pub const INVERTED: u16 = 1 << 5;
    pub const BARREL1: u16 = 1 << 6;
    pub const BARREL2: u16 = 1 << 7;
    pub const CANCEL: u16 = 1 << 8;
}

pub mod mouse_buttons {
    pub const LEFT_DOWN: u8 = 1 << 0;
    pub const LEFT_UP: u8 = 1 << 1;
    pub const RIGHT_DOWN: u8 = 1 << 2;
    pub const RIGHT_UP: u8 = 1 << 3;
    pub const MIDDLE_DOWN: u8 = 1 << 4;
    pub const MIDDLE_UP: u8 = 1 << 5;
}

pub mod key_mods {
    pub const CTRL: u8 = 1 << 0;
    pub const SHIFT: u8 = 1 << 1;
    pub const ALT: u8 = 1 << 2;
    pub const WIN: u8 = 1 << 3;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    pub msg_type: MsgType,
    pub flags: u8,
    pub seq: u32,
    pub timestamp_us: u64,
}

impl PacketHeader {
    pub fn write_to(&self, dst: &mut [u8]) -> Result<(), ProtoError> {
        if dst.len() < HEADER_SIZE {
            return Err(ProtoError::TooShort {
                expected: HEADER_SIZE,
                actual: dst.len(),
            });
        }
        dst[0..2].copy_from_slice(&MAGIC_VER.to_le_bytes());
        dst[2] = self.msg_type as u8;
        dst[3] = self.flags;
        dst[4..8].copy_from_slice(&self.seq.to_le_bytes());
        dst[8..16].copy_from_slice(&self.timestamp_us.to_le_bytes());
        Ok(())
    }

    pub fn parse(src: &[u8]) -> Result<(Self, &[u8]), ProtoError> {
        if src.len() < HEADER_SIZE {
            return Err(ProtoError::TooShort {
                expected: HEADER_SIZE,
                actual: src.len(),
            });
        }
        let magic = u16::from_le_bytes([src[0], src[1]]);
        if magic != MAGIC_VER {
            return Err(ProtoError::InvalidMagic(magic));
        }
        let msg_type = MsgType::try_from(src[2])?;
        let flags = src[3];
        let seq = u32::from_le_bytes([src[4], src[5], src[6], src[7]]);
        let timestamp_us = u64::from_le_bytes([
            src[8], src[9], src[10], src[11], src[12], src[13], src[14], src[15],
        ]);
        Ok((
            Self {
                msg_type,
                flags,
                seq,
                timestamp_us,
            },
            &src[HEADER_SIZE..],
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoShardHeader {
    pub shard_idx: u16,
    pub data_shards: u16,
    pub parity_shards: u16,
    pub total_frame_len: u32,
}

impl VideoShardHeader {
    pub fn write_to(&self, dst: &mut [u8]) -> Result<(), ProtoError> {
        if dst.len() < VIDEO_SHARD_SUBHEADER_SIZE {
            return Err(ProtoError::TooShort {
                expected: VIDEO_SHARD_SUBHEADER_SIZE,
                actual: dst.len(),
            });
        }
        dst[0..2].copy_from_slice(&self.shard_idx.to_le_bytes());
        dst[2..4].copy_from_slice(&self.data_shards.to_le_bytes());
        dst[4..6].copy_from_slice(&self.parity_shards.to_le_bytes());
        dst[6..8].copy_from_slice(&0u16.to_le_bytes());
        dst[8..12].copy_from_slice(&self.total_frame_len.to_le_bytes());
        Ok(())
    }

    pub fn parse(src: &[u8]) -> Result<(Self, &[u8]), ProtoError> {
        if src.len() < VIDEO_SHARD_SUBHEADER_SIZE {
            return Err(ProtoError::TooShort {
                expected: VIDEO_SHARD_SUBHEADER_SIZE,
                actual: src.len(),
            });
        }
        let shard_idx = u16::from_le_bytes([src[0], src[1]]);
        let data_shards = u16::from_le_bytes([src[2], src[3]]);
        let parity_shards = u16::from_le_bytes([src[4], src[5]]);
        let total_frame_len = u32::from_le_bytes([src[8], src[9], src[10], src[11]]);
        Ok((
            Self {
                shard_idx,
                data_shards,
                parity_shards,
                total_frame_len,
            },
            &src[VIDEO_SHARD_SUBHEADER_SIZE..],
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPos {
    pub norm_x: u16,
    pub norm_y: u16,
    pub visible: bool,
    pub shape_id: u16,
}

impl CursorPos {
    pub const SIZE: usize = 8;

    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_SIZE + Self::SIZE];
        let hdr = PacketHeader {
            msg_type: MsgType::CursorPos,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut out);
        out[16..18].copy_from_slice(&self.norm_x.to_le_bytes());
        out[18..20].copy_from_slice(&self.norm_y.to_le_bytes());
        out[20] = u8::from(self.visible);
        out[21] = 0;
        out[22..24].copy_from_slice(&self.shape_id.to_le_bytes());
        out
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        if src.len() < Self::SIZE {
            return Err(ProtoError::TooShort {
                expected: Self::SIZE,
                actual: src.len(),
            });
        }
        Ok(Self {
            norm_x: u16::from_le_bytes([src[0], src[1]]),
            norm_y: u16::from_le_bytes([src[2], src[3]]),
            visible: src[4] != 0,
            shape_id: u16::from_le_bytes([src[6], src[7]]),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorShape {
    pub shape_id: u16,
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    pub rgba: Vec<u8>,
}

pub fn fnv1a_shape_id(width: u16, height: u16, hotspot_x: u16, hotspot_y: u16, rgba: &[u8]) -> u16 {
    let mut hash: u32 = 0x811c_9dc5;
    for b in width
        .to_le_bytes()
        .into_iter()
        .chain(height.to_le_bytes())
        .chain(hotspot_x.to_le_bytes())
        .chain(hotspot_y.to_le_bytes())
        .chain(rgba.iter().copied())
    {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    let id = ((hash >> 16) ^ hash) as u16;
    if id == 0 {
        1
    } else {
        id
    }
}

pub fn rle_encode_rgba32(rgba: &[u8]) -> Vec<u8> {
    let pixels = rgba.len() / 4;
    let mut out = Vec::with_capacity(rgba.len() / 2);
    let mut i = 0usize;
    while i < pixels {
        let px = &rgba[i * 4..i * 4 + 4];
        let mut run = 1u8;
        while i + (run as usize) < pixels && run < 255 {
            let next = &rgba[(i + run as usize) * 4..(i + run as usize) * 4 + 4];
            if next == px {
                run += 1;
            } else {
                break;
            }
        }
        out.push(run);
        out.extend_from_slice(px);
        i += run as usize;
    }
    out
}

pub fn rle_decode_rgba32(rle: &[u8], expected_pixels: usize) -> Option<Vec<u8>> {
    if rle.len() % 5 != 0 || expected_pixels > 256 * 256 {
        return None;
    }
    let mut out = Vec::with_capacity(expected_pixels * 4);
    for chunk in rle.chunks_exact(5) {
        let count = chunk[0] as usize;
        if count == 0 || (out.len() / 4) + count > expected_pixels {
            return None;
        }
        for _ in 0..count {
            out.extend_from_slice(&chunk[1..5]);
        }
    }
    if out.len() == expected_pixels * 4 {
        Some(out)
    } else {
        None
    }
}

pub fn downsample_rgba_2x(width: u16, height: u16, rgba: &[u8]) -> (u16, u16, Vec<u8>) {
    let nw = (width / 2).max(1);
    let nh = (height / 2).max(1);
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    for y in 0..nh as usize {
        for x in 0..nw as usize {
            let sx = (x * 2).min(width as usize - 1);
            let sy = (y * 2).min(height as usize - 1);
            let src_off = (sy * width as usize + sx) * 4;
            let dst_off = (y * nw as usize + x) * 4;
            if src_off + 4 <= rgba.len() {
                out[dst_off..dst_off + 4].copy_from_slice(&rgba[src_off..src_off + 4]);
            }
        }
    }
    (nw, nh, out)
}

impl CursorShape {
    pub const SUBHEADER_SIZE: usize = 14;

    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Vec<u8> {
        let mut w = self.width;
        let mut h = self.height;
        let mut hx = self.hotspot_x;
        let mut hy = self.hotspot_y;
        let mut rgba = self.rgba.clone();

        let mut rle = rle_encode_rgba32(&rgba);
        while rle.len() > 1150 && w > 16 && h > 16 {
            let (nw, nh, next_rgba) = downsample_rgba_2x(w, h, &rgba);
            w = nw;
            h = nh;
            hx /= 2;
            hy /= 2;
            rgba = next_rgba;
            rle = rle_encode_rgba32(&rgba);
        }

        let (encoding, payload): (u8, &[u8]) = if rle.len() <= rgba.len() {
            (1, &rle)
        } else if rgba.len() <= 1150 {
            (0, &rgba)
        } else {
            let take = (rle.len()).min(1150);
            (1, &rle[..take])
        };

        let mut out = vec![0u8; HEADER_SIZE + Self::SUBHEADER_SIZE + payload.len()];
        let hdr = PacketHeader {
            msg_type: MsgType::CursorShape,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut out);
        out[16..18].copy_from_slice(&self.shape_id.to_le_bytes());
        out[18..20].copy_from_slice(&w.to_le_bytes());
        out[20..22].copy_from_slice(&h.to_le_bytes());
        out[22..24].copy_from_slice(&hx.to_le_bytes());
        out[24..26].copy_from_slice(&hy.to_le_bytes());
        out[26] = encoding;
        out[27] = 0;
        out[28..30].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        out[30..].copy_from_slice(payload);
        out
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        if src.len() < Self::SUBHEADER_SIZE {
            return Err(ProtoError::TooShort {
                expected: Self::SUBHEADER_SIZE,
                actual: src.len(),
            });
        }
        let shape_id = u16::from_le_bytes([src[0], src[1]]);
        let width = u16::from_le_bytes([src[2], src[3]]);
        let height = u16::from_le_bytes([src[4], src[5]]);
        let hotspot_x = u16::from_le_bytes([src[6], src[7]]);
        let hotspot_y = u16::from_le_bytes([src[8], src[9]]);
        let encoding = src[10];
        let data_len = u16::from_le_bytes([src[12], src[13]]) as usize;
        if src.len() < Self::SUBHEADER_SIZE + data_len || width == 0 || height == 0 {
            return Err(ProtoError::InvalidCursorShape);
        }
        let pixel_data = &src[Self::SUBHEADER_SIZE..Self::SUBHEADER_SIZE + data_len];
        let expected_pixels = width as usize * height as usize;
        let rgba = match encoding {
            0 => {
                if pixel_data.len() != expected_pixels * 4 {
                    return Err(ProtoError::InvalidCursorShape);
                }
                pixel_data.to_vec()
            }
            1 => rle_decode_rgba32(pixel_data, expected_pixels)
                .ok_or(ProtoError::InvalidCursorShape)?,
            _ => return Err(ProtoError::InvalidCursorShape),
        };
        Ok(Self {
            shape_id,
            width,
            height,
            hotspot_x,
            hotspot_y,
            rgba,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PenInput {
    pub pen_flags: u16,
    pub norm_x: u16,
    pub norm_y: u16,
    pub pressure: u16,
    pub tilt_x: i8,
    pub tilt_y: i8,
    pub client_event_us: u32,
}

impl PenInput {
    pub const SIZE: usize = 16;

    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_SIZE + Self::SIZE];
        let hdr = PacketHeader {
            msg_type: MsgType::PenInput,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut out);
        out[16..18].copy_from_slice(&self.pen_flags.to_le_bytes());
        out[18..20].copy_from_slice(&self.norm_x.to_le_bytes());
        out[20..22].copy_from_slice(&self.norm_y.to_le_bytes());
        out[22..24].copy_from_slice(&self.pressure.to_le_bytes());
        out[24] = self.tilt_x as u8;
        out[25] = self.tilt_y as u8;
        out[26..28].copy_from_slice(&0u16.to_le_bytes());
        out[28..32].copy_from_slice(&self.client_event_us.to_le_bytes());
        out
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        if src.len() < Self::SIZE {
            return Err(ProtoError::TooShort {
                expected: Self::SIZE,
                actual: src.len(),
            });
        }
        Ok(Self {
            pen_flags: u16::from_le_bytes([src[0], src[1]]),
            norm_x: u16::from_le_bytes([src[2], src[3]]),
            norm_y: u16::from_le_bytes([src[4], src[5]]),
            pressure: u16::from_le_bytes([src[6], src[7]]),
            tilt_x: src[8] as i8,
            tilt_y: src[9] as i8,
            client_event_us: u32::from_le_bytes([src[12], src[13], src[14], src[15]]),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchContact {
    pub contact_id: u16,
    pub state: u8,
    pub norm_x: u16,
    pub norm_y: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchInput {
    pub contacts: Vec<TouchContact>,
}

impl TouchInput {
    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Vec<u8> {
        let count = self.contacts.len().min(10);
        let mut out = vec![0u8; HEADER_SIZE + 2 + count * 8];
        let hdr = PacketHeader {
            msg_type: MsgType::TouchInput,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut out);
        out[16] = count as u8;
        out[17] = 0;
        for (idx, c) in self.contacts.iter().take(count).enumerate() {
            let off = 18 + idx * 8;
            out[off..off + 2].copy_from_slice(&c.contact_id.to_le_bytes());
            out[off + 2] = c.state;
            out[off + 3] = 0;
            out[off + 4..off + 6].copy_from_slice(&c.norm_x.to_le_bytes());
            out[off + 6..off + 8].copy_from_slice(&c.norm_y.to_le_bytes());
        }
        out
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        if src.len() < 2 {
            return Err(ProtoError::TooShort {
                expected: 2,
                actual: src.len(),
            });
        }
        let count = src[0];
        if count > 10 {
            return Err(ProtoError::InvalidCount(count));
        }
        let needed = 2 + (count as usize) * 8;
        if src.len() < needed {
            return Err(ProtoError::TooShort {
                expected: needed,
                actual: src.len(),
            });
        }
        let mut contacts = Vec::with_capacity(count as usize);
        for idx in 0..count as usize {
            let off = 2 + idx * 8;
            contacts.push(TouchContact {
                contact_id: u16::from_le_bytes([src[off], src[off + 1]]),
                state: src[off + 2],
                norm_x: u16::from_le_bytes([src[off + 4], src[off + 5]]),
                norm_y: u16::from_le_bytes([src[off + 6], src[off + 7]]),
            });
        }
        Ok(Self { contacts })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackTelemetry {
    pub last_frame_id: u32,
    pub last_frame_send_us: u64,
    pub last_frame_recv_us: u64,
    pub loss_permille: u16,
    pub fec_recovered: u16,
    pub decode_us: u16,
    pub request_idr: bool,
}

impl FeedbackTelemetry {
    pub const SIZE: usize = 28;

    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_SIZE + Self::SIZE];
        let hdr = PacketHeader {
            msg_type: MsgType::FeedbackTelemetry,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut out);
        out[16..20].copy_from_slice(&self.last_frame_id.to_le_bytes());
        out[20..28].copy_from_slice(&self.last_frame_send_us.to_le_bytes());
        out[28..36].copy_from_slice(&self.last_frame_recv_us.to_le_bytes());
        out[36..38].copy_from_slice(&self.loss_permille.to_le_bytes());
        out[38..40].copy_from_slice(&self.fec_recovered.to_le_bytes());
        out[40..42].copy_from_slice(&self.decode_us.to_le_bytes());
        out[42] = u8::from(self.request_idr);
        out[43] = 0;
        out
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        if src.len() < Self::SIZE {
            return Err(ProtoError::TooShort {
                expected: Self::SIZE,
                actual: src.len(),
            });
        }
        Ok(Self {
            last_frame_id: u32::from_le_bytes([src[0], src[1], src[2], src[3]]),
            last_frame_send_us: u64::from_le_bytes([
                src[4], src[5], src[6], src[7], src[8], src[9], src[10], src[11],
            ]),
            last_frame_recv_us: u64::from_le_bytes([
                src[12], src[13], src[14], src[15], src[16], src[17], src[18], src[19],
            ]),
            loss_permille: u16::from_le_bytes([src[20], src[21]]),
            fec_recovered: u16::from_le_bytes([src[22], src[23]]),
            decode_us: u16::from_le_bytes([src[24], src[25]]),
            request_idr: src[26] != 0,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControlHandshake {
    pub role: String,
    pub mode: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codecs: Vec<String>,
    pub max_bitrate_kbps: u32,
    pub device_name: String,
    #[serde(default)]
    pub pub_key_b64: String,
    #[serde(default)]
    pub pin_proof: String,
    #[serde(default)]
    pub raw_lan: bool,
    #[serde(default)]
    pub monitor_index: usize,
    #[serde(default)]
    pub extend_position: String,
    #[serde(default)]
    pub error: String,
}

impl ControlHandshake {
    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Result<Vec<u8>, ProtoError> {
        let json = serde_json::to_vec(self)?;
        let mut out = vec![0u8; HEADER_SIZE + json.len()];
        let hdr = PacketHeader {
            msg_type: MsgType::ControlHandshake,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        hdr.write_to(&mut out)?;
        out[HEADER_SIZE..].copy_from_slice(&json);
        Ok(out)
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        Ok(serde_json::from_slice(src)?)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveryMonitor {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveryBeacon {
    pub magic: String,
    pub host_name: String,
    pub udp_port: u16,
    pub tcp_port: u16,
    pub monitors: Vec<DiscoveryMonitor>,
    pub vdd_installed: bool,
    /// Extend Mode's driver is blocked by Windows policy (ARM64 + Secure Boot).
    #[serde(default)]
    pub vdd_blocked: bool,
    pub arch: String,
    pub encrypted: bool,
    #[serde(default)]
    pub host_pubkey_b64: String,
}

pub fn encode_ping_pong(is_pong: bool, seq: u32, timestamp_us: u64) -> Vec<u8> {
    let mut out = vec![0u8; HEADER_SIZE];
    let hdr = PacketHeader {
        msg_type: if is_pong { MsgType::Pong } else { MsgType::Ping },
        flags: flags::PRIORITY,
        seq,
        timestamp_us,
    };
    let _ = hdr.write_to(&mut out);
    out
}

pub fn wrap_udtv1_frame(packet: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + packet.len());
    out.extend_from_slice(&(packet.len() as u32).to_le_bytes());
    out.extend_from_slice(packet);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelativeInput {
    pub kind: u8,
    pub buttons_or_mods: u8,
    pub dx_or_vk: i16,
    pub dy: i16,
    pub wheel_y: i16,
    pub wheel_x: i16,
}

impl RelativeInput {
    pub const SIZE: usize = 12;
    pub const KIND_MOUSE: u8 = 0;
    pub const KIND_KEY_CHORD: u8 = 1;
    /// Types one UTF-16 code unit (`dx_or_vk` as u16) as text; surrogate pairs come as two packets in order.
    pub const KIND_TEXT: u8 = 2;

    pub fn encode_packet(&self, seq: u32, timestamp_us: u64) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_SIZE + Self::SIZE];
        let hdr = PacketHeader {
            msg_type: MsgType::RelativeInput,
            flags: flags::PRIORITY,
            seq,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut out);
        out[16] = self.kind;
        out[17] = self.buttons_or_mods;
        out[18..20].copy_from_slice(&self.dx_or_vk.to_le_bytes());
        out[20..22].copy_from_slice(&self.dy.to_le_bytes());
        out[22..24].copy_from_slice(&self.wheel_y.to_le_bytes());
        out[24..26].copy_from_slice(&self.wheel_x.to_le_bytes());
        out[26..28].copy_from_slice(&0u16.to_le_bytes());
        out
    }

    pub fn parse_payload(src: &[u8]) -> Result<Self, ProtoError> {
        if src.len() < Self::SIZE {
            return Err(ProtoError::TooShort {
                expected: Self::SIZE,
                actual: src.len(),
            });
        }
        Ok(Self {
            kind: src[0],
            buttons_or_mods: src[1],
            dx_or_vk: i16::from_le_bytes([src[2], src[3]]),
            dy: i16::from_le_bytes([src[4], src[5]]),
            wheel_y: i16::from_le_bytes([src[6], src[7]]),
            wheel_x: i16::from_le_bytes([src[8], src[9]]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_packets() {
        let cur = CursorPos {
            norm_x: 12345,
            norm_y: 54321,
            visible: true,
            shape_id: 7,
        };
        let pkt = cur.encode_packet(42, 999_999);
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::CursorPos);
        assert_eq!(hdr.seq, 42);
        assert_eq!(CursorPos::parse_payload(body).unwrap(), cur);

        let pen = PenInput {
            pen_flags: pen_flags::INRANGE | pen_flags::INCONTACT | pen_flags::DOWN,
            norm_x: 32768,
            norm_y: 16384,
            pressure: 768,
            tilt_x: -35,
            tilt_y: 22,
            client_event_us: 123_456,
        };
        let pkt = pen.encode_packet(7, 888_888);
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::PenInput);
        assert_eq!(PenInput::parse_payload(body).unwrap(), pen);

        let touch = TouchInput {
            contacts: vec![
                TouchContact {
                    contact_id: 1,
                    state: 0,
                    norm_x: 100,
                    norm_y: 200,
                },
                TouchContact {
                    contact_id: 2,
                    state: 1,
                    norm_x: 300,
                    norm_y: 400,
                },
            ],
        };
        let pkt = touch.encode_packet(8, 777);
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::TouchInput);
        assert_eq!(TouchInput::parse_payload(body).unwrap(), touch);

        let fb = FeedbackTelemetry {
            last_frame_id: 99,
            last_frame_send_us: 10_000,
            last_frame_recv_us: 14_500,
            loss_permille: 12,
            fec_recovered: 3,
            decode_us: 4200,
            request_idr: true,
        };
        let pkt = fb.encode_packet(9, 14_550);
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::FeedbackTelemetry);
        assert_eq!(FeedbackTelemetry::parse_payload(body).unwrap(), fb);

        let hs = ControlHandshake {
            role: "client".into(),
            mode: "mirror".into(),
            width: 2560,
            height: 1600,
            fps: 120,
            codecs: vec!["hevc".into(), "h264".into()],
            max_bitrate_kbps: 45_000,
            device_name: "Tab S9".into(),
            pub_key_b64: String::new(),
            pin_proof: String::new(),
            raw_lan: true,
            monitor_index: 0,
            extend_position: "right".into(),
            error: String::new(),
        };
        let pkt = hs.encode_packet(1, 500).unwrap();
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::ControlHandshake);
        assert_eq!(ControlHandshake::parse_payload(body).unwrap(), hs);

        let ping = encode_ping_pong(false, 55, 1_234_567);
        let (hdr, body) = PacketHeader::parse(&ping).unwrap();
        assert_eq!(hdr.msg_type, MsgType::Ping);
        assert!(body.is_empty());

        let rel_mouse = RelativeInput {
            kind: RelativeInput::KIND_MOUSE,
            buttons_or_mods: mouse_buttons::LEFT_DOWN | mouse_buttons::LEFT_UP,
            dx_or_vk: -12,
            dy: 8,
            wheel_y: 120,
            wheel_x: -60,
        };
        let pkt = rel_mouse.encode_packet(101, 2_000);
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::RelativeInput);
        assert_eq!(RelativeInput::parse_payload(body).unwrap(), rel_mouse);

        let rel_key = RelativeInput {
            kind: RelativeInput::KIND_KEY_CHORD,
            buttons_or_mods: key_mods::CTRL,
            dx_or_vk: 0x5A,
            dy: 0,
            wheel_y: 0,
            wheel_x: 0,
        };
        let pkt = rel_key.encode_packet(102, 3_000);
        let (_, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(RelativeInput::parse_payload(body).unwrap(), rel_key);

        // 'é' and a high surrogate (above i16::MAX) survive the round trip as raw u16 units.
        for unit in [0x00E9u16, 0xD83D] {
            let rel_text = RelativeInput {
                kind: RelativeInput::KIND_TEXT,
                buttons_or_mods: 0,
                dx_or_vk: unit as i16,
                dy: 0,
                wheel_y: 0,
                wheel_x: 0,
            };
            let pkt = rel_text.encode_packet(103, 4_000);
            let (_, body) = PacketHeader::parse(&pkt).unwrap();
            let parsed = RelativeInput::parse_payload(body).unwrap();
            assert_eq!(parsed, rel_text);
            assert_eq!(parsed.dx_or_vk as u16, unit);
        }
    }

    #[test]
    fn cursor_shape_rle_cross_language_vector_and_downsample() {
        let pixels = vec![
            0xFF, 0xFF, 0xFF, 0xFF,
            0xFF, 0xFF, 0xFF, 0xFF,
            0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0xFF,
        ];
        let rle = rle_encode_rgba32(&pixels);
        let hex: String = rle.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "02ffffffff010000000001000000ff");

        let shape = CursorShape {
            shape_id: 0x1234,
            width: 2,
            height: 2,
            hotspot_x: 1,
            hotspot_y: 0,
            rgba: pixels,
        };
        let pkt = shape.encode_packet(10, 4444);
        let (hdr, body) = PacketHeader::parse(&pkt).unwrap();
        assert_eq!(hdr.msg_type, MsgType::CursorShape);
        assert_eq!(CursorShape::parse_payload(body).unwrap(), shape);

        // Large noisy 64x64 cursor must downsample automatically to fit <= 1200 bytes
        let mut noisy = vec![0u8; 64 * 64 * 4];
        for (idx, b) in noisy.iter_mut().enumerate() {
            *b = ((idx * 73 + 19) & 0xFF) as u8;
        }
        let big = CursorShape {
            shape_id: 0x5678,
            width: 64,
            height: 64,
            hotspot_x: 16,
            hotspot_y: 16,
            rgba: noisy,
        };
        let big_pkt = big.encode_packet(11, 5555);
        assert!(big_pkt.len() <= 1200);
        let (_, big_body) = PacketHeader::parse(&big_pkt).unwrap();
        let parsed = CursorShape::parse_payload(big_body).unwrap();
        assert!(parsed.width <= 32 && parsed.height <= 32);
    }
}
