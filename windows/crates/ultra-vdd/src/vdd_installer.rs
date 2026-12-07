use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// How `install_vdd.ps1` finished (its exit code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VddInstallOutcome {
    Installed,
    RebootRequired,
    BlockedByPolicy,
    Failed(u32),
    /// The installer could not be waited on (e.g. launched through cmd).
    Unknown,
}

impl VddInstallOutcome {
    pub fn from_exit_code(code: u32) -> Self {
        match code {
            0 => Self::Installed,
            3 => Self::BlockedByPolicy,
            4 => Self::RebootRequired,
            c => Self::Failed(c),
        }
    }
}

pub fn find_bundled_vdd_script() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("vdd").join("install_vdd.ps1"));
            candidates.push(dir.join("drivers").join("vdd").join("install_vdd.ps1"));
            candidates.push(dir.join("vdd").join("install_vdd.bat"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("packaging").join("vdd").join("install_vdd.ps1"));
        candidates.push(cwd.join("..").join("packaging").join("vdd").join("install_vdd.ps1"));
        candidates.push(cwd.join("packaging").join("vdd").join("install_vdd.bat"));
    }
    candidates.into_iter().find(|p| p.exists())
}

/// Starts the installer elevated (UAC prompt on this thread) and reports its outcome on the
/// returned channel once it exits. The installer runs with `-Quiet`, so it closes by itself.
pub fn launch_elevated_vdd_install(script: &Path) -> anyhow::Result<Receiver<VddInstallOutcome>> {
    if !script.exists() {
        anyhow::bail!("VDD installer script not found: {}", script.display());
    }
    let is_ps1 = script
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.eq_ignore_ascii_case("ps1"))
        .unwrap_or(false);

    let (exe, args) = if is_ps1 {
        (
            to_wide("powershell.exe"),
            to_wide(&format!(
                "-NoProfile -ExecutionPolicy Bypass -File \"{}\" -Quiet",
                script.display()
            )),
        )
    } else {
        (to_wide("cmd.exe"), to_wide(&format!("/c \"{}\"", script.display())))
    };
    let verb = to_wide("runas");

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info)? };

    let (tx, rx) = channel();
    // HANDLE is not Send; pass the raw value to the waiter thread, which owns and closes it.
    let raw = info.hProcess.0 as isize;
    std::thread::spawn(move || {
        let outcome = if raw == 0 {
            VddInstallOutcome::Unknown
        } else {
            let h = HANDLE(raw as *mut _);
            unsafe {
                WaitForSingleObject(h, INFINITE);
                let mut code = 0u32;
                let res = if GetExitCodeProcess(h, &mut code).is_ok() {
                    if is_ps1 { VddInstallOutcome::from_exit_code(code) } else { VddInstallOutcome::Unknown }
                } else {
                    VddInstallOutcome::Unknown
                };
                let _ = CloseHandle(h);
                res
            }
        };
        let _ = tx.send(outcome);
    });
    Ok(rx)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_installer_exit_codes() {
        assert_eq!(VddInstallOutcome::from_exit_code(0), VddInstallOutcome::Installed);
        assert_eq!(VddInstallOutcome::from_exit_code(3), VddInstallOutcome::BlockedByPolicy);
        assert_eq!(VddInstallOutcome::from_exit_code(4), VddInstallOutcome::RebootRequired);
        assert_eq!(VddInstallOutcome::from_exit_code(1), VddInstallOutcome::Failed(1));
    }
}
