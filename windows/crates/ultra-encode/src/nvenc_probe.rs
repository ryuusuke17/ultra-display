#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NvencCapabilities {
    pub max_api_major: u32,
    pub max_api_minor: u32,
}

#[cfg(target_arch = "x86_64")]
pub fn probe_nvenc() -> Option<NvencCapabilities> {
    use windows::core::{s, w};
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    type NvEncodeAPIGetMaxSupportedVersionFn = unsafe extern "system" fn(*mut u32) -> i32;

    unsafe {
        let module = LoadLibraryW(w!("nvEncodeAPI64.dll")).ok()?;
        let result = (|| {
            let proc = GetProcAddress(module, s!("NvEncodeAPIGetMaxSupportedVersion"))?;
            let func: NvEncodeAPIGetMaxSupportedVersionFn = std::mem::transmute(proc);
            let mut version = 0u32;
            let status = func(&mut version);
            if status == 0 {
                Some(NvencCapabilities {
                    max_api_major: version >> 4,
                    max_api_minor: version & 0xF,
                })
            } else {
                None
            }
        })();
        let _ = FreeLibrary(module);
        result
    }
}

#[cfg(not(target_arch = "x86_64"))]
pub fn probe_nvenc() -> Option<NvencCapabilities> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_does_not_panic() {
        let _ = probe_nvenc();
    }
}
