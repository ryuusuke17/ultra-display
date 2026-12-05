use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn find_bundled_vdd_script() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("vdd").join("install_vdd.bat"));
            candidates.push(dir.join("vdd").join("install_vdd.ps1"));
            candidates.push(dir.join("drivers").join("vdd").join("install_vdd.bat"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("packaging").join("vdd").join("install_vdd.bat"));
        candidates.push(cwd.join("packaging").join("vdd").join("install_vdd.ps1"));
        candidates.push(cwd.join("..").join("packaging").join("vdd").join("install_vdd.bat"));
    }
    candidates.into_iter().find(|p| p.exists())
}

pub fn launch_elevated_vdd_install(script: &Path) -> anyhow::Result<()> {
    if !script.exists() {
        anyhow::bail!("VDD installer script not found: {}", script.display());
    }
    let verb = to_wide("runas");
    let is_ps1 = script
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.eq_ignore_ascii_case("ps1"))
        .unwrap_or(false);

    let (exe, args) = if is_ps1 {
        (
            to_wide("powershell.exe"),
            to_wide(&format!(
                "-NoProfile -ExecutionPolicy Bypass -File \"{}\"",
                script.display()
            )),
        )
    } else {
        (
            to_wide("cmd.exe"),
            to_wide(&format!("/c \"{}\"", script.display())),
        )
    };

    let h = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (h.0 as isize) <= 32 {
        anyhow::bail!("ShellExecuteW failed with code {}", h.0 as isize);
    }
    Ok(())
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
