use std::net::{SocketAddr, UdpSocket};
use std::os::windows::io::AsRawSocket;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};
use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::NetworkManagement::QoS::{
    QOSAddSocketToFlow, QOSCloseHandle, QOSCreateHandle, QOSRemoveSocketFromFlow,
    QOSTrafficTypeAudioVideo, QOS_NON_ADAPTIVE_FLOW, QOS_VERSION,
};
use windows::Win32::NetworkManagement::WiFi::{
    wlan_intf_opcode_media_streaming_mode, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanOpenHandle, WlanSetInterface, WLAN_INTERFACE_INFO_LIST,
};
use windows::Win32::Networking::WinSock::{
    setsockopt, AF_INET, IN_ADDR, IN_ADDR_0, IPPROTO_IP, IP_TOS, SOCKADDR, SOCKADDR_IN, SOCKET,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateWaitableTimerExW,
    SetWaitableTimer, WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    TIMER_ALL_ACCESS,
};

/// Enables Windows WLAN Media Streaming Mode on all Wi-Fi interfaces while active,
/// stopping periodic 50–200 ms Windows background Wi-Fi scan spikes.
pub struct WlanMediaStreamingGuard {
    client_handle: Option<HANDLE>,
    interfaces: Vec<GUID>,
}

impl WlanMediaStreamingGuard {
    pub fn activate() -> Self {
        unsafe {
            let mut negotiated = 0u32;
            let mut handle = HANDLE::default();
            if WlanOpenHandle(2, None, &mut negotiated, &mut handle) != 0 || handle.is_invalid() {
                debug!("WlanOpenHandle unavailable (no WLAN service or Ethernet-only PC)");
                return Self {
                    client_handle: None,
                    interfaces: Vec::new(),
                };
            }

            let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(handle, None, &mut list_ptr) != 0 || list_ptr.is_null() {
                let _ = WlanCloseHandle(handle, None);
                return Self {
                    client_handle: None,
                    interfaces: Vec::new(),
                };
            }

            let count = (*list_ptr).dwNumberOfItems as usize;
            let infos = std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count);
            let mut enabled = Vec::new();
            let enable_val = BOOL(1);
            for info in infos {
                let guid = info.InterfaceGuid;
                let res = WlanSetInterface(
                    handle,
                    &guid,
                    wlan_intf_opcode_media_streaming_mode,
                    std::mem::size_of::<BOOL>() as u32,
                    &enable_val as *const BOOL as *const _,
                    None,
                );
                if res == 0 {
                    enabled.push(guid);
                }
            }
            WlanFreeMemory(list_ptr as *const _);

            if !enabled.is_empty() {
                info!(interfaces = enabled.len(), "WLAN Media Streaming Mode enabled");
            }
            Self {
                client_handle: Some(handle),
                interfaces: enabled,
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.client_handle.is_some() && !self.interfaces.is_empty()
    }
}

impl Drop for WlanMediaStreamingGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.client_handle.take() {
            unsafe {
                let disable_val = BOOL(0);
                for guid in &self.interfaces {
                    let _ = WlanSetInterface(
                        handle,
                        guid,
                        wlan_intf_opcode_media_streaming_mode,
                        std::mem::size_of::<BOOL>() as u32,
                        &disable_val as *const BOOL as *const _,
                        None,
                    );
                }
                let _ = WlanCloseHandle(handle, None);
            }
            if !self.interfaces.is_empty() {
                info!("WLAN Media Streaming Mode restored");
            }
        }
    }
}

/// Manages QWAVE WMM AC_VI traffic-flow priority + IP_TOS DSCP AF41 on UDP streaming sockets.
pub struct QosFlowGuard {
    qos_handle: Option<HANDLE>,
    flow_id: u32,
}

impl QosFlowGuard {
    pub fn new() -> Self {
        unsafe {
            let ver = QOS_VERSION {
                MajorVersion: 1,
                MinorVersion: 0,
            };
            let mut handle = HANDLE::default();
            if QOSCreateHandle(&ver, &mut handle).as_bool() && !handle.is_invalid() {
                Self {
                    qos_handle: Some(handle),
                    flow_id: 0,
                }
            } else {
                warn!("QOSCreateHandle failed; falling back to socket DSCP only");
                Self {
                    qos_handle: None,
                    flow_id: 0,
                }
            }
        }
    }

    pub fn attach_udp_peer(&mut self, sock: &UdpSocket, peer: SocketAddr) -> bool {
        self.detach(sock);
        unsafe {
            let raw_sock = SOCKET(sock.as_raw_socket() as usize);
            // Set DSCP AF41 (0x88) at socket level as well.
            let tos: i32 = 0x88;
            let tos_bytes = tos.to_ne_bytes();
            let _ = setsockopt(raw_sock, IPPROTO_IP.0, IP_TOS, Some(&tos_bytes));

            let (Some(handle), SocketAddr::V4(v4)) = (self.qos_handle, peer) else {
                return false;
            };
            let octets = v4.ip().octets();
            let sin = SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: v4.port().to_be(),
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(octets),
                    },
                },
                sin_zero: [0; 8],
            };
            let mut flow_id = 0u32;
            let ok = QOSAddSocketToFlow(
                handle,
                raw_sock,
                Some(&sin as *const SOCKADDR_IN as *const SOCKADDR),
                QOSTrafficTypeAudioVideo,
                QOS_NON_ADAPTIVE_FLOW,
                &mut flow_id,
            )
            .as_bool();
            if ok {
                self.flow_id = flow_id;
                info!(flow_id, %peer, "QWAVE WMM AudioVideo QoS flow attached");
                true
            } else {
                debug!(%peer, "QOSAddSocketToFlow declined (DSCP AF41 still applied)");
                false
            }
        }
    }

    pub fn detach(&mut self, sock: &UdpSocket) {
        if self.flow_id != 0 {
            if let Some(handle) = self.qos_handle {
                unsafe {
                    let raw_sock = SOCKET(sock.as_raw_socket() as usize);
                    let _ = QOSRemoveSocketFromFlow(handle, raw_sock, self.flow_id, 0);
                }
            }
            self.flow_id = 0;
        }
    }
}

impl Default for QosFlowGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for QosFlowGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.qos_handle.take() {
            unsafe {
                let _ = QOSCloseHandle(handle);
            }
        }
    }
}

/// Requests 1 ms Windows multimedia timer resolution for the lifetime of the stream.
pub struct HighResTimerGuard;

impl HighResTimerGuard {
    pub fn new() -> Self {
        unsafe {
            let _ = timeBeginPeriod(1);
        }
        Self
    }
}

impl Default for HighResTimerGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = timeEndPeriod(1);
        }
    }
}

/// Elevates the capture/encode/send thread to Windows MMCSS "Games" real-time scheduling.
pub struct MmcssThreadGuard {
    handle: Option<HANDLE>,
}

impl MmcssThreadGuard {
    pub fn enter_games() -> Self {
        unsafe {
            let mut task_idx = 0u32;
            match AvSetMmThreadCharacteristicsW(w!("Games"), &mut task_idx) {
                Ok(h) if !h.is_invalid() => {
                    debug!(task_idx, "entered MMCSS Games scheduling");
                    Self { handle: Some(h) }
                }
                _ => Self { handle: None },
            }
        }
    }
}

impl Drop for MmcssThreadGuard {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = AvRevertMmThreadCharacteristics(h);
            }
        }
    }
}

/// Sub-millisecond UDP packet pacer backed by `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`.
pub struct MicroPacer {
    timer: Option<HANDLE>,
}

impl MicroPacer {
    pub fn new() -> Self {
        unsafe {
            match CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            ) {
                Ok(h) if !h.is_invalid() => Self { timer: Some(h) },
                _ => Self { timer: None },
            }
        }
    }

    pub fn sleep_us(&self, us: u32) {
        if us == 0 {
            return;
        }
        let target = Instant::now() + Duration::from_micros(us as u64);
        if us >= 250 {
            if let Some(timer) = self.timer {
                unsafe {
                    let due_100ns = -((us as i64 - 100).max(50) * 10);
                    if SetWaitableTimer(timer, &due_100ns, 0, None, None, false).is_ok() {
                        let _ = WaitForSingleObject(timer, INFINITE);
                    }
                }
            }
        }
        while Instant::now() < target {
            std::hint::spin_loop();
        }
    }
}

impl Default for MicroPacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MicroPacer {
    fn drop(&mut self) {
        if let Some(h) = self.timer.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_initialize_and_drop_cleanly() {
        let _mmcss = MmcssThreadGuard::enter_games();
        let _timer = HighResTimerGuard::new();
        let _wlan = WlanMediaStreamingGuard::activate();
        let _qos = QosFlowGuard::new();
    }

    #[test]
    fn micro_pacer_sleeps_accurately() {
        let pacer = MicroPacer::new();
        let start = Instant::now();
        pacer.sleep_us(400);
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_micros(300));
        assert!(elapsed < Duration::from_millis(20));
    }
}
