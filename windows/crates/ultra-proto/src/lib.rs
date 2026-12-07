pub mod abr;
pub mod crypto;
pub mod fec;
pub mod packet;
pub mod sps_patcher;

pub const MAGIC_VER: u16 = 0x5541;
/// `ControlHandshake.error` the host sends when the user presses Disconnect on the PC
/// (`"HOST_DISCONNECTED: <PC name>"`). Kotlin: `HOST_DISCONNECTED_CODE` in StreamClient.kt.
pub const HOST_DISCONNECTED: &str = "HOST_DISCONNECTED";
pub const HEADER_SIZE: usize = 16;
pub const VIDEO_SHARD_SUBHEADER_SIZE: usize = 12;
pub const MAX_SHARD_PAYLOAD: usize = 1200;
pub const DISCOVERY_PORT: u16 = 48789;
pub const DEFAULT_PORT: u16 = 48790;
pub const DISCOVERY_MAGIC: &str = "ULTRADISPLAY_V1";
