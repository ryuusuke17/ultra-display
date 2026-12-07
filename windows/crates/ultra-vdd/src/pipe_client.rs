//! Client for the MttVDD control pipe (`\\.\pipe\MTTVirtualDisplayPipe`).
//!
//! Protocol (VirtualDrivers/Virtual-Display-Driver `Driver.cpp`):
//! - Message-mode pipe, one command per connection.
//! - Commands are UTF-16LE `wchar_t` text matched by prefix (`wcsncmp`); no newline or NUL needed.
//! - `SETDISPLAYCOUNT <n>` rewrites `<count>` in `vdd_settings.xml` and reloads the adapter.
//!   `RELOAD_DRIVER` re-reads `vdd_settings.xml`. Neither sends a reply.
//! - `PING` answers with narrow ASCII `PONG` (log lines may also be forwarded on the pipe).

use std::io::{ErrorKind, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_PIPE_BUSY, ERROR_SEM_TIMEOUT, HANDLE};
use windows::Win32::System::Pipes::{PeekNamedPipe, WaitNamedPipeW};

pub const VDD_PIPE_PATH: &str = r"\\.\pipe\MTTVirtualDisplayPipe";

/// Right after `RELOAD_DRIVER` / `SETDISPLAYCOUNT` the driver restarts and the pipe server is
/// briefly gone, so "not found" is retried for the whole connect window.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(3000);
const REPLY_TIMEOUT: Duration = Duration::from_millis(800);

/// Encodes a pipe command the way the driver reads it: UTF-16LE, no terminator.
pub fn encode_command(cmd: &str) -> Vec<u8> {
    cmd.trim()
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect()
}

/// True when the pipe server exists (an instance may be busy). Does not connect,
/// so it never consumes the driver's listening instance.
pub fn pipe_available(pipe_path: &str) -> bool {
    let wide = to_wide(pipe_path);
    unsafe {
        if WaitNamedPipeW(PCWSTR(wide.as_ptr()), 1).as_bool() {
            return true;
        }
        let err = GetLastError();
        err == ERROR_SEM_TIMEOUT || err == ERROR_PIPE_BUSY
    }
}

/// Waits up to `timeout` for the pipe server to exist (e.g. after the driver reloaded).
pub fn wait_for_pipe(pipe_path: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if pipe_available(pipe_path) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn open_pipe(pipe_path: &str) -> anyhow::Result<std::fs::File> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let wide = to_wide(pipe_path);
    loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(pipe_path) {
            Ok(f) => return Ok(f),
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    anyhow::bail!("VDD control pipe stayed busy for {CONNECT_TIMEOUT:?}");
                }
                unsafe {
                    let _ = WaitNamedPipeW(PCWSTR(wide.as_ptr()), remaining.as_millis() as u32);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if Instant::now() >= deadline {
                    anyhow::bail!("VDD control pipe not found ({pipe_path}); is the driver running?");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(anyhow::anyhow!("open VDD control pipe: {e}")),
        }
    }
}

/// Sends one command. When `want_reply` is set, waits up to `REPLY_TIMEOUT` for any reply
/// without blocking forever on drivers that never answer.
pub fn send_vdd_pipe_command(
    pipe_path: &str,
    cmd: &str,
    want_reply: bool,
) -> anyhow::Result<Option<String>> {
    let mut pipe = open_pipe(pipe_path)?;
    pipe.write_all(&encode_command(cmd))?;
    pipe.flush()?;
    if !want_reply {
        return Ok(None);
    }

    let handle = HANDLE(pipe.as_raw_handle());
    let deadline = Instant::now() + REPLY_TIMEOUT;
    let mut reply = Vec::new();
    while Instant::now() < deadline {
        let mut avail = 0u32;
        let peek = unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut avail), None) };
        if peek.is_err() {
            break; // server closed the connection
        }
        if avail > 0 {
            let mut buf = vec![0u8; avail as usize];
            match pipe.read(&mut buf) {
                Ok(n) => reply.extend_from_slice(&buf[..n]),
                Err(e) if e.raw_os_error() == Some(234) => reply.extend_from_slice(&buf), // ERROR_MORE_DATA
                Err(_) => break,
            }
            if decode_reply(&reply).contains("PONG") {
                break;
            }
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(Some(decode_reply(&reply)))
}

/// Replies are mostly narrow ASCII (`SendToPipe`), but `GETSETTINGS` answers in UTF-16LE.
pub fn decode_reply(bytes: &[u8]) -> String {
    let looks_utf16 = bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).all(|&b| b == 0);
    let text = if looks_utf16 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()
}

/// Sets the number of virtual monitors. The driver rewrites the XML and reloads itself.
pub fn vdd_set_display_count(pipe_path: &str, count: usize) -> anyhow::Result<()> {
    send_vdd_pipe_command(pipe_path, &format!("SETDISPLAYCOUNT {count}"), false)?;
    Ok(())
}

/// Makes the driver re-read `vdd_settings.xml` (new resolutions / refresh rates).
pub fn vdd_reload_driver(pipe_path: &str) -> anyhow::Result<()> {
    send_vdd_pipe_command(pipe_path, "RELOAD_DRIVER", false)?;
    Ok(())
}

/// True if the driver answers `PING`.
pub fn vdd_ping(pipe_path: &str) -> bool {
    matches!(
        send_vdd_pipe_command(pipe_path, "PING", true),
        Ok(Some(reply)) if reply.contains("PONG")
    )
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_commands_as_utf16le_without_terminator() {
        assert_eq!(encode_command("PING"), vec![b'P', 0, b'I', 0, b'N', 0, b'G', 0]);
        let set = encode_command("SETDISPLAYCOUNT 1\n");
        assert_eq!(set.len(), "SETDISPLAYCOUNT 1".len() * 2);
        assert_eq!(&set[set.len() - 2..], &[b'1', 0]);
    }

    #[test]
    fn decodes_narrow_and_wide_replies() {
        assert_eq!(decode_reply(b"PONG"), "PONG");
        let wide: Vec<u8> = "SETTINGS DEBUG=false\0"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert_eq!(decode_reply(&wide), "SETTINGS DEBUG=false");
    }
}
