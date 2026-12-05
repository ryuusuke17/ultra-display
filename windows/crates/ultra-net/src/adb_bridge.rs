use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tracing::{debug, info, warn};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
}

pub fn encode_adb_wire_cmd(cmd: &str) -> Vec<u8> {
    format!("{:04x}{}", cmd.len(), cmd).into_bytes()
}

fn read_exact_4_or_err(stream: &mut TcpStream) -> anyhow::Result<[u8; 4]> {
    let mut status = [0u8; 4];
    stream.read_exact(&mut status)?;
    Ok(status)
}

fn read_length_prefixed(stream: &mut TcpStream) -> anyhow::Result<String> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let len = usize::from_str_radix(std::str::from_utf8(&len_buf)?, 16)?;
    let mut data = vec![0u8; len];
    stream.read_exact(&mut data)?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

fn send_adb_host_cmd(cmd: &str) -> anyhow::Result<String> {
    let mut stream = TcpStream::connect_timeout(
        &"127.0.0.1:5037".parse().unwrap(),
        Duration::from_millis(400),
    )?;
    stream.set_read_timeout(Some(Duration::from_millis(800)))?;
    stream.set_write_timeout(Some(Duration::from_millis(800)))?;
    stream.write_all(&encode_adb_wire_cmd(cmd))?;

    let status = read_exact_4_or_err(&mut stream)?;
    if &status == b"OKAY" {
        let mut rest = String::new();
        let _ = stream.read_to_string(&mut rest);
        return Ok(rest);
    }
    let err_msg = read_length_prefixed(&mut stream).unwrap_or_default();
    Err(anyhow::anyhow!(
        "ADB host command '{cmd}' failed: {} {err_msg}",
        String::from_utf8_lossy(&status)
    ))
}

fn send_adb_device_cmd(serial: &str, device_cmd: &str) -> anyhow::Result<String> {
    let mut stream = TcpStream::connect_timeout(
        &"127.0.0.1:5037".parse().unwrap(),
        Duration::from_millis(500),
    )?;
    stream.set_read_timeout(Some(Duration::from_millis(1000)))?;
    stream.set_write_timeout(Some(Duration::from_millis(800)))?;

    // Step 1: Switch this socket to the device transport (host:transport:<serial>).
    let transport_cmd = format!("host:transport:{serial}");
    stream.write_all(&encode_adb_wire_cmd(&transport_cmd))?;
    let status1 = read_exact_4_or_err(&mut stream)?;
    if &status1 != b"OKAY" {
        let msg = read_length_prefixed(&mut stream).unwrap_or_default();
        anyhow::bail!("ADB host:transport failed for {serial}: {msg}");
    }

    // Step 2: Send the device-side command (e.g. reverse:forward:tcp:47990;tcp:47990).
    stream.write_all(&encode_adb_wire_cmd(device_cmd))?;
    let status2 = read_exact_4_or_err(&mut stream)?;
    if &status2 != b"OKAY" {
        let msg = read_length_prefixed(&mut stream).unwrap_or_default();
        anyhow::bail!("ADB device command '{device_cmd}' rejected: {msg}");
    }

    // Step 3: Device adbd sends a second OKAY/FAIL status for reverse:forward.
    let status3 = read_exact_4_or_err(&mut stream)?;
    if &status3 != b"OKAY" {
        let msg = read_length_prefixed(&mut stream).unwrap_or_default();
        anyhow::bail!("ADB device command '{device_cmd}' failed on device: {msg}");
    }
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut rest = String::new();
    let _ = stream.read_to_string(&mut rest);
    Ok(rest)
}

pub fn list_adb_devices() -> anyhow::Result<Vec<AdbDevice>> {
    let mut stream = TcpStream::connect_timeout(
        &"127.0.0.1:5037".parse().unwrap(),
        Duration::from_millis(300),
    )?;
    stream.set_read_timeout(Some(Duration::from_millis(600)))?;
    stream.write_all(&encode_adb_wire_cmd("host:devices"))?;
    let status = read_exact_4_or_err(&mut stream)?;
    if &status != b"OKAY" {
        return Ok(Vec::new());
    }
    let body = read_length_prefixed(&mut stream)?;
    let mut out = Vec::new();
    for line in body.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(serial), Some(state)) = (parts.next(), parts.next()) {
            out.push(AdbDevice {
                serial: serial.to_string(),
                state: state.to_string(),
            });
        }
    }
    Ok(out)
}

fn adb_binary_candidates() -> Vec<String> {
    let mut candidates = vec![
        "adb".to_string(),
        r"C:\Program Files\platform-tools\adb.exe".to_string(),
    ];
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(format!(r"{local_app}\Android\Sdk\platform-tools\adb.exe"));
    }
    candidates
}

pub fn ensure_adb_reverse(serial: &str, port: u16) -> anyhow::Result<()> {
    ensure_adb_reverse_pair(serial, port, port)
}

pub fn ensure_adb_reverse_pair(serial: &str, remote_port: u16, local_port: u16) -> anyhow::Result<()> {
    let dev_cmd = format!("reverse:forward:tcp:{remote_port};tcp:{local_port}");
    if send_adb_device_cmd(serial, &dev_cmd).is_ok() {
        return Ok(());
    }

    // Fallback to host:reverse or CLI binary if raw device socket failed.
    let legacy_host_cmd = format!("host:reverse:forward:tcp:{remote_port};tcp:{local_port}");
    if send_adb_host_cmd(&legacy_host_cmd).is_ok() {
        return Ok(());
    }

    let remote_spec = format!("tcp:{remote_port}");
    let local_spec = format!("tcp:{local_port}");
    for bin in adb_binary_candidates() {
        let mut cmd = Command::new(&bin);
        cmd.args(["-s", serial, "reverse", &remote_spec, &local_spec]);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(status) = cmd.status() {
            if status.success() {
                return Ok(());
            }
        }
    }

    anyhow::bail!("Failed to set adb reverse tcp:{remote_port} -> tcp:{local_port} for {serial}")
}

pub fn try_start_adb_server() {
    for bin in adb_binary_candidates() {
        let mut cmd = Command::new(&bin);
        cmd.arg("start-server");
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        if let Ok(status) = cmd.status() {
            if status.success() {
                info!(%bin, "started adb server");
                return;
            }
        }
    }
    debug!("adb binary not launched (may already be running or absent)");
}

/// Background watcher that keeps `adb reverse tcp:<device_port> tcp:<host_port>` active for any attached Android device.
pub fn spawn_adb_watcher(
    stop: Arc<AtomicBool>,
    adb_device_present: Arc<AtomicBool>,
    host_port: Arc<AtomicU16>,
    client_port: u16,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("ultra-adb-watch".into())
        .spawn(move || {
            let mut started_once = false;
            let mut configured: Vec<(String, u16)> = Vec::new();
            let mut ticks = 0u32;
            while !stop.load(Ordering::Relaxed) {
                ticks = ticks.wrapping_add(1);
                if ticks % 10 == 0 {
                    // Periodically re-verify/re-apply reverse tunnel in case cable was replugged.
                    configured.clear();
                }
                let local_port = host_port.load(Ordering::Relaxed);
                match list_adb_devices() {
                    Ok(devs) => {
                        let online: Vec<String> = devs
                            .into_iter()
                            .filter(|d| d.state == "device")
                            .map(|d| d.serial)
                            .collect();
                        adb_device_present.store(!online.is_empty(), Ordering::Relaxed);
                        for serial in &online {
                            let key = (serial.clone(), local_port);
                            if !configured.contains(&key) {
                                match ensure_adb_reverse_pair(serial, client_port, local_port) {
                                    Ok(()) => {
                                        info!(%serial, remote_port = client_port, local_port, "ADB reverse tunnel active");
                                        configured.push(key);
                                    }
                                    Err(e) => {
                                        warn!(%serial, err = %e, "ADB reverse failed");
                                    }
                                }
                            }
                        }
                        configured.retain(|(s, p)| online.contains(s) && *p == local_port);
                    }
                    Err(_) => {
                        adb_device_present.store(false, Ordering::Relaxed);
                        configured.clear();
                        if !started_once {
                            try_start_adb_server();
                            started_once = true;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(1200));
            }
        })
        .expect("spawn adb watcher")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_adb_transport_and_reverse_wire_frames() {
        assert_eq!(
            encode_adb_wire_cmd("host:transport:9de620af"),
            b"0017host:transport:9de620af"
        );
        assert_eq!(
            encode_adb_wire_cmd("reverse:forward:tcp:47990;tcp:47990"),
            b"0023reverse:forward:tcp:47990;tcp:47990"
        );
    }
}
