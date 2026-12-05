//! Detects the Virtual Display Driver device node and whether Windows code-integrity
//! policy will let it load at all.

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
    SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW, CM_DEVNODE_STATUS_FLAGS, CM_PROB,
    CR_SUCCESS, DIGCF_PRESENT, DN_HAS_PROBLEM, DN_STARTED, GUID_DEVCLASS_DISPLAY,
    SPDRP_HARDWAREID, SP_DEVINFO_DATA,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
use windows::Win32::System::SystemInformation::{
    GetNativeSystemInfo, PROCESSOR_ARCHITECTURE_ARM64, SYSTEM_INFO,
};

/// Hardware ID of the VirtualDrivers MttVDD root-enumerated device.
pub const VDD_HARDWARE_ID: &str = r"Root\MttVDD";
/// Published INF name prefix inside the driver store (`mttvdd.inf_<arch>_<hash>`).
const VDD_DRIVER_STORE_PREFIX: &str = "mttvdd.inf_";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VddDevice {
    pub present: bool,
    pub started: bool,
    /// Device Manager problem code (e.g. 28 = driver not installed, 52 = signature).
    pub problem_code: Option<u32>,
}

/// Finds the present `Root\MttVDD` device node in the Display class.
pub fn find_vdd_device() -> VddDevice {
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_DISPLAY),
            PCWSTR::null(),
            HWND::default(),
            DIGCF_PRESENT,
        ) else {
            return VddDevice::default();
        };

        let mut found = VddDevice::default();
        let mut idx = 0u32;
        loop {
            let mut data = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(set, idx, &mut data).is_err() {
                break;
            }
            idx += 1;

            let mut buf = [0u8; 1024];
            if SetupDiGetDeviceRegistryPropertyW(set, &data, SPDRP_HARDWAREID, None, Some(&mut buf), None)
                .is_err()
            {
                continue;
            }
            if !multi_sz_contains(&buf, VDD_HARDWARE_ID) {
                continue;
            }

            let mut status = CM_DEVNODE_STATUS_FLAGS(0);
            let mut problem = CM_PROB(0);
            found.present = true;
            if CM_Get_DevNode_Status(&mut status, &mut problem, data.DevInst, 0) == CR_SUCCESS {
                found.started = (status & DN_STARTED) == DN_STARTED;
                if (status & DN_HAS_PROBLEM) == DN_HAS_PROBLEM {
                    found.problem_code = Some(problem.0);
                }
            }
            if found.started {
                break;
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        found
    }
}

/// True if a MttVDD driver package has been accepted into the driver store.
pub fn driver_package_staged() -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let repo = std::path::Path::new(&root).join(r"System32\DriverStore\FileRepository");
    std::fs::read_dir(repo)
        .map(|entries| {
            entries.flatten().any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with(VDD_DRIVER_STORE_PREFIX)
            })
        })
        .unwrap_or(false)
}

/// Windows on ARM with Secure Boot only loads Microsoft-signed (WHCP/attested) display
/// drivers. The SignPath-signed MttVDD is rejected there with 0x800B0109.
pub fn is_arm64_secure_boot() -> bool {
    is_native_arm64() && secure_boot_enabled()
}

pub fn is_native_arm64() -> bool {
    unsafe {
        let mut si = SYSTEM_INFO::default();
        GetNativeSystemInfo(&mut si);
        si.Anonymous.Anonymous.wProcessorArchitecture == PROCESSOR_ARCHITECTURE_ARM64
    }
}

pub fn secure_boot_enabled() -> bool {
    let subkey = to_wide(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State");
    let value = to_wide("UEFISecureBootEnabled");
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    rc == ERROR_SUCCESS && data == 1
}

/// Reads `HKLM\SOFTWARE\MikeTheTech\VirtualDisplayDriver\VDDPATH` if the driver set it.
pub fn registry_vdd_path() -> Option<String> {
    let subkey = to_wide(r"SOFTWARE\MikeTheTech\VirtualDisplayDriver");
    let value = to_wide("VDDPATH");
    let mut buf = [0u16; 520];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            windows::Win32::System::Registry::RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let s = utf16_to_string(&buf);
    (!s.trim().is_empty()).then(|| s.trim().to_string())
}

/// Case-insensitive search of a REG_MULTI_SZ (UTF-16LE bytes) for `needle`.
pub(crate) fn multi_sz_contains(bytes: &[u8], needle: &str) -> bool {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    units
        .split(|&u| u == 0)
        .filter(|s| !s.is_empty())
        .any(|s| String::from_utf16_lossy(s).eq_ignore_ascii_case(needle))
}

fn utf16_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_hardware_id_in_multi_sz() {
        let bytes: Vec<u8> = "ROOT\\MTTVDD\0MttVDD\0\0"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert!(multi_sz_contains(&bytes, VDD_HARDWARE_ID));
        assert!(!multi_sz_contains(&bytes, r"Root\Other"));
    }
}
