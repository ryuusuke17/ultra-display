use std::net::Ipv4Addr;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_INCLUDE_PREFIX, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    UsbTether,
    HotspotOrWifi,
    EthernetLan,
}

impl AdapterKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::UsbTether => "USB Tether",
            Self::HotspotOrWifi => "Wi-Fi / Hotspot",
            Self::EthernetLan => "Ethernet LAN",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalNetInterface {
    pub name: String,
    pub description: String,
    pub ip: Ipv4Addr,
    pub prefix_len: u8,
    pub broadcast: Ipv4Addr,
    pub kind: AdapterKind,
}

pub fn compute_directed_broadcast(ip: Ipv4Addr, prefix_len: u8) -> Ipv4Addr {
    if prefix_len == 0 {
        return Ipv4Addr::BROADCAST;
    }
    if prefix_len >= 32 {
        return ip;
    }
    let mask = !0u32 << (32 - prefix_len);
    Ipv4Addr::from(u32::from(ip) | !mask)
}

pub fn classify_adapter(friendly_name: &str, description: &str, if_type: u32) -> AdapterKind {
    let combined = format!("{friendly_name} {description}").to_ascii_lowercase();
    if combined.contains("rndis")
        || combined.contains("remote ndis")
        || combined.contains("usb")
        || combined.contains("tether")
        || combined.contains("android")
    {
        AdapterKind::UsbTether
    } else if if_type == 71
        || combined.contains("wi-fi")
        || combined.contains("wifi")
        || combined.contains("wireless")
        || combined.contains("wlan")
        || combined.contains("802.11")
        || combined.contains("hotspot")
    {
        AdapterKind::HotspotOrWifi
    } else {
        AdapterKind::EthernetLan
    }
}

pub fn same_ipv4_subnet(a: Ipv4Addr, b: Ipv4Addr, prefix_len: u8) -> bool {
    if prefix_len == 0 {
        return true;
    }
    let mask = if prefix_len >= 32 {
        !0u32
    } else {
        !0u32 << (32 - prefix_len)
    };
    (u32::from(a) & mask) == (u32::from(b) & mask)
}

pub fn enumerate_local_interfaces() -> Vec<LocalNetInterface> {
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u8> = vec![0u8; size as usize];

    let mut rc = unsafe {
        GetAdaptersAddresses(
            AF_INET.0 as u32,
            GAA_FLAG_INCLUDE_PREFIX,
            None,
            Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
            &mut size,
        )
    };
    if rc == ERROR_BUFFER_OVERFLOW.0 {
        buf.resize(size as usize, 0);
        rc = unsafe {
            GetAdaptersAddresses(
                AF_INET.0 as u32,
                GAA_FLAG_INCLUDE_PREFIX,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut size,
            )
        };
    }
    if rc != NO_ERROR.0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut ptr = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !ptr.is_null() {
        let adapter = unsafe { &*ptr };
        // IF_TYPE_SOFTWARE_LOOPBACK = 24
        if adapter.OperStatus == IfOperStatusUp && adapter.IfType != 24 {
            let name = unsafe { pwstr_to_string(adapter.FriendlyName.0) };
            let description = unsafe { pwstr_to_string(adapter.Description.0) };
            let kind = classify_adapter(&name, &description, adapter.IfType);

            let mut ua = adapter.FirstUnicastAddress;
            while !ua.is_null() {
                let uref = unsafe { &*ua };
                let sa = uref.Address.lpSockaddr;
                if !sa.is_null() {
                    let family = unsafe { (*sa).sa_family };
                    if family == AF_INET {
                        let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
                        let bytes = unsafe { sin.sin_addr.S_un.S_un_b };
                        let ip = Ipv4Addr::new(bytes.s_b1, bytes.s_b2, bytes.s_b3, bytes.s_b4);
                        // Skip loopback (127/8) and APIPA link-local (169.254/16)
                        if !ip.is_loopback() && !ip.is_link_local() {
                            let prefix_len = if uref.OnLinkPrefixLength == 0 || uref.OnLinkPrefixLength > 32 {
                                24
                            } else {
                                uref.OnLinkPrefixLength
                            };
                            out.push(LocalNetInterface {
                                name: name.clone(),
                                description: description.clone(),
                                ip,
                                prefix_len,
                                broadcast: compute_directed_broadcast(ip, prefix_len),
                                kind,
                            });
                        }
                    }
                }
                ua = uref.Next;
            }
        }
        ptr = adapter.Next;
    }

    // Prefer USB Tether first, then Wi-Fi/Hotspot, then Ethernet
    out.sort_by_key(|iface| match iface.kind {
        AdapterKind::UsbTether => 0,
        AdapterKind::HotspotOrWifi => 1,
        AdapterKind::EthernetLan => 2,
    });
    out
}

unsafe fn pwstr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directed_broadcast_calculations() {
        assert_eq!(
            compute_directed_broadcast(Ipv4Addr::new(192, 168, 42, 129), 24),
            Ipv4Addr::new(192, 168, 42, 255)
        );
        assert_eq!(
            compute_directed_broadcast(Ipv4Addr::new(10, 0, 12, 5), 22),
            Ipv4Addr::new(10, 0, 15, 255)
        );
        assert_eq!(
            compute_directed_broadcast(Ipv4Addr::new(172, 20, 10, 2), 28),
            Ipv4Addr::new(172, 20, 10, 15)
        );
    }

    #[test]
    fn classifies_adapters_accurately() {
        assert_eq!(
            classify_adapter("Ethernet 4", "Remote NDIS based Internet Sharing Device", 6),
            AdapterKind::UsbTether
        );
        assert_eq!(
            classify_adapter("Wi-Fi", "Intel(R) Wi-Fi 6E AX211 160MHz", 71),
            AdapterKind::HotspotOrWifi
        );
        assert_eq!(
            classify_adapter("Ethernet", "Realtek PCIe 2.5GbE Family Controller", 6),
            AdapterKind::EthernetLan
        );
    }
}
