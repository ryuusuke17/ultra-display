pub mod adb_bridge;
pub mod discovery;
pub mod transport;
pub mod usb_tether;
pub mod wifi_opt;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub struct StreamStats {
    pub connected: AtomicBool,
    pub is_adb_usb: AtomicBool,
    pub wlan_media_mode: AtomicBool,
    pub qos_active: AtomicBool,
    pub intra_refresh_active: AtomicBool,
    pub encrypted_session: AtomicBool,
    pub extend_mode_active: AtomicBool,
    pub usb_tether_present: AtomicBool,
    pub bitrate_kbps: AtomicU32,
    pub fps: AtomicU32,
    pub capture_us: AtomicU32,
    pub encode_us: AtomicU32,
    pub rtt_us: AtomicU32,
    pub fec_parity_pct: AtomicU32,
    pub loss_permille: AtomicU32,
    pub pacing_window_us: AtomicU32,
    pub frames_sent: AtomicU64,
    pub cursor_packets_sent: AtomicU64,
    pub fec_recovered_total: AtomicU64,
    pub pen_events_injected: AtomicU64,
    pub touch_events_injected: AtomicU64,
    pub uipi_blocked_count: AtomicU64,
    /// Windows refused to create the synthetic touch / pen device, so input is dropped.
    pub touch_device_failed: AtomicBool,
    pub pen_device_failed: AtomicBool,
    /// Encoded stream size of the current session.
    pub stream_width: AtomicU32,
    pub stream_height: AtomicU32,
}

impl StreamStats {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn reset_session(&self) {
        self.connected.store(false, Ordering::Relaxed);
        self.is_adb_usb.store(false, Ordering::Relaxed);
        self.wlan_media_mode.store(false, Ordering::Relaxed);
        self.qos_active.store(false, Ordering::Relaxed);
        self.intra_refresh_active.store(false, Ordering::Relaxed);
        self.encrypted_session.store(false, Ordering::Relaxed);
        self.extend_mode_active.store(false, Ordering::Relaxed);
        self.fps.store(0, Ordering::Relaxed);
        self.capture_us.store(0, Ordering::Relaxed);
        self.encode_us.store(0, Ordering::Relaxed);
        self.rtt_us.store(0, Ordering::Relaxed);
        self.loss_permille.store(0, Ordering::Relaxed);
        self.pacing_window_us.store(0, Ordering::Relaxed);
        self.uipi_blocked_count.store(0, Ordering::Relaxed);
        self.touch_device_failed.store(false, Ordering::Relaxed);
        self.pen_device_failed.store(false, Ordering::Relaxed);
        self.stream_width.store(0, Ordering::Relaxed);
        self.stream_height.store(0, Ordering::Relaxed);
    }
}
