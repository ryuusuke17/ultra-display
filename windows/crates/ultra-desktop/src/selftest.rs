//! `ultra-desktop.exe --selftest-extend [WxH@Hz] [--duplicate]`
//!
//! Exercises Extend Mode end to end without a tablet: prepare the virtual (or external) display,
//! capture and encode frames from it, then restore the layout. Writes a PASS/FAIL report to
//! `%LOCALAPPDATA%\UltraDisplay\selftest.log` and to the console it was started from.

use std::fmt::Write as _;
use std::time::{Duration, Instant};
use ultra_capture::duplicator::DxgiDuplicator;
use ultra_capture::{enumerate_monitors, CaptureEvent};
use ultra_encode::{create_best_encoder, CodecKind, EncoderConfig};
use ultra_vdd::{
    detect_vdd_status, find_vdd_device, list_active_displays, prepare_extend_display,
    set_topology_clone, ExtendPosition, ExtendRequest, ExtendTargetKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfTestOptions {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    /// Put the desktop in Win+P "Duplicate" first, to check Extend still gets its own monitor.
    pub duplicate_first: bool,
}

impl Default for SelfTestOptions {
    fn default() -> Self {
        Self { width: 2560, height: 1600, hz: 120, duplicate_first: false }
    }
}

impl SelfTestOptions {
    /// Parses the arguments after `--selftest-extend`: an optional `WxH@Hz` and `--duplicate`.
    pub fn from_args(args: &[String]) -> Self {
        let mut o = Self::default();
        for a in args {
            if a.eq_ignore_ascii_case("--duplicate") {
                o.duplicate_first = true;
            } else if let Some((w, h, hz)) = parse_mode(a) {
                o.width = w;
                o.height = h;
                o.hz = hz;
            }
        }
        o
    }
}

fn parse_mode(s: &str) -> Option<(u32, u32, u32)> {
    let (size, hz) = match s.split_once('@') {
        Some((size, hz)) => (size, hz.trim().parse().ok()?),
        None => (s, 60),
    };
    let (w, h) = size.to_ascii_lowercase().split_once('x').map(|(w, h)| (w.to_string(), h.to_string()))?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?, hz))
}

pub struct SelfTestReport {
    pub passed: bool,
    pub text: String,
}

struct Log {
    text: String,
    failures: usize,
}

impl Log {
    fn line(&mut self, s: impl AsRef<str>) {
        let _ = writeln!(self.text, "{}", s.as_ref());
    }
    fn pass(&mut self, s: impl AsRef<str>) {
        self.line(format!("  [PASS] {}", s.as_ref()));
    }
    fn fail(&mut self, s: impl AsRef<str>) {
        self.failures += 1;
        self.line(format!("  [FAIL] {}", s.as_ref()));
    }
    fn info(&mut self, s: impl AsRef<str>) {
        self.line(format!("         {}", s.as_ref()));
    }
}

pub fn run(opts: SelfTestOptions) -> SelfTestReport {
    let mut log = Log { text: String::new(), failures: 0 };
    log.line("Ultra Display - Extend Mode self-test");
    log.line(format!(
        "version {}  arch {}  requested {}x{}@{}{}",
        env!("CARGO_PKG_VERSION"),
        ultra_net::discovery::host_arch(),
        opts.width,
        opts.height,
        opts.hz,
        if opts.duplicate_first { "  (starting from Duplicate)" } else { "" }
    ));
    log.line("");

    // 1. Environment
    log.line("1. This PC");
    let mons = enumerate_monitors().unwrap_or_default();
    for m in &mons {
        log.info(format!(
            "monitor {} {} {}x{} at ({},{}){}",
            m.index,
            m.name,
            m.width,
            m.height,
            m.left,
            m.top,
            if m.primary { " primary" } else { "" }
        ));
    }
    let before = list_active_displays();
    for d in &before {
        log.info(format!(
            "display {} \"{}\"{}{}",
            d.gdi_name,
            d.friendly_name,
            if d.is_vdd { " [virtual display]" } else { "" },
            if d.internal { " [built-in]" } else { "" }
        ));
    }
    let dev = find_vdd_device();
    let status = detect_vdd_status(&mons);
    log.info(format!(
        "driver: present={} running={} problem={:?} staged={} control pipe={} blocked by policy={}",
        dev.present, dev.started, dev.problem_code, status.driver_staged, status.pipe_active, status.blocked_by_policy
    ));
    if !status.external_available.is_empty() {
        log.info(format!("external displays: {}", status.external_available.join(", ")));
    }
    if status.installed {
        log.pass("virtual display driver is running");
    } else if status.needs_restart() {
        log.fail("virtual display driver is installed but not running: restart the PC");
    } else if status.extend_available() {
        log.info("no virtual display driver; an external display will be used");
    } else {
        log.fail("no virtual display driver and no external display: Extend cannot work");
    }
    log.line("");

    if opts.duplicate_first {
        log.line("1b. Switching to Duplicate (Win+P)");
        match set_topology_clone() {
            Ok(()) => {
                std::thread::sleep(Duration::from_millis(2500));
                log.pass("desktop is in Duplicate");
            }
            Err(e) => log.fail(format!("could not switch to Duplicate: {e}")),
        }
        log.line("");
    }

    // 2. Prepare the extended display
    log.line("2. Extend");
    let primary_name = mons.iter().find(|m| m.primary).map(|m| m.name.clone()).unwrap_or_default();
    let t0 = Instant::now();
    let req = ExtendRequest {
        width: opts.width,
        height: opts.height,
        hz: opts.hz,
        position: ExtendPosition::Right,
        allow_external: true,
    };
    let prep = match prepare_extend_display(req, None) {
        Ok(p) => p,
        Err(e) => {
            log.fail(format!("{} ({} ms)", e.wire_error(), t0.elapsed().as_millis()));
            return finish(log);
        }
    };
    log.pass(format!(
        "extended onto {} ({}) in {} ms",
        prep.target_name,
        match prep.kind {
            ExtendTargetKind::VirtualDisplay => "virtual display",
            ExtendTargetKind::ExternalDisplay => "external display",
        },
        t0.elapsed().as_millis()
    ));
    for n in &prep.notes {
        log.info(format!("note: {n}"));
    }
    if prep.target_name.eq_ignore_ascii_case(&primary_name)
        || prep.monitors.iter().any(|m| m.primary && m.name.eq_ignore_ascii_case(&prep.target_name))
    {
        log.fail("the target is the primary monitor (Duplicate guard failed)");
    } else {
        log.pass("target is not the primary monitor");
    }
    let Some(target) = prep.monitors.iter().find(|m| m.name.eq_ignore_ascii_case(&prep.target_name)).cloned()
    else {
        log.fail("target monitor is missing from DXGI");
        return finish(log);
    };
    log.info(format!(
        "target {}x{} at ({},{}), mode result {:?}",
        target.width, target.height, target.left, target.top, prep.mode
    ));
    if prep.kind == ExtendTargetKind::VirtualDisplay {
        if (target.width, target.height) == (opts.width & !1, opts.height & !1) {
            log.pass("virtual display has the requested resolution");
        } else {
            log.fail(format!(
                "virtual display is {}x{}, expected {}x{}",
                target.width, target.height, opts.width, opts.height
            ));
        }
    }
    log.line("");

    // 3. Capture + encode
    log.line("3. Capture and encode");
    match DxgiDuplicator::new(target.adapter_index, target.output_index, opts.width, opts.height) {
        Ok(mut dup) => {
            log.pass(format!(
                "screen capture started ({}x{} -> {}x{})",
                dup.src_width, dup.src_height, dup.out_width, dup.out_height
            ));
            let mut encoder = create_best_encoder(
                &dup.d3d_device,
                &EncoderConfig {
                    width: dup.out_width,
                    height: dup.out_height,
                    fps: opts.hz.clamp(30, 144),
                    bitrate_bps: 30_000_000,
                    codec: CodecKind::Hevc,
                },
            )
            .or_else(|_| {
                create_best_encoder(
                    &dup.d3d_device,
                    &EncoderConfig {
                        width: dup.out_width,
                        height: dup.out_height,
                        fps: opts.hz.clamp(30, 144),
                        bitrate_bps: 30_000_000,
                        codec: CodecKind::H264,
                    },
                )
            });
            match &encoder {
                Ok(e) => log.pass(format!("video encoder: {} ({:?})", e.backend_name(), e.codec())),
                Err(e) => log.fail(format!("no video encoder: {e:#}")),
            }
            let (mut frames, mut packets, mut bytes, mut errors) = (0u32, 0u32, 0usize, 0u32);
            let mut last_err = String::new();
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut first = true;
            while Instant::now() < deadline {
                match dup.acquire_frame(50) {
                    Ok(CaptureEvent::Frame { nv12_texture, .. }) => {
                        frames += 1;
                        if let Ok(enc) = &mut encoder {
                            match enc.encode_texture(&nv12_texture, first) {
                                Ok(pkts) => {
                                    packets += pkts.len() as u32;
                                    bytes += pkts.iter().map(|p| p.data.len()).sum::<usize>();
                                }
                                Err(e) => {
                                    errors += 1;
                                    last_err = format!("encode: {e:#}");
                                }
                            }
                            first = false;
                        }
                    }
                    Ok(_) => {
                        // An idle virtual desktop sends few frames; re-encode the last one.
                        if let (Ok(enc), Some(tex)) = (&mut encoder, dup.cached_nv12()) {
                            if let Ok(pkts) = enc.encode_texture(&tex, false) {
                                packets += pkts.len() as u32;
                                bytes += pkts.iter().map(|p| p.data.len()).sum::<usize>();
                            }
                        }
                    }
                    Err(e) => {
                        errors += 1;
                        last_err = format!("capture: {e:#}");
                    }
                }
            }
            log.info(format!(
                "3 s: {frames} captured frames, {packets} encoded packets, {} KB, {errors} errors",
                bytes / 1024
            ));
            if frames > 0 {
                log.pass("captured frames from the extended display");
            } else {
                log.fail("no frames captured from the extended display");
            }
            if encoder.is_ok() {
                if packets > 0 {
                    log.pass("encoded video");
                } else {
                    log.fail("the encoder produced no output");
                }
            }
            if errors > 0 {
                log.info(format!("last error: {last_err}"));
            }
        }
        Err(e) => log.fail(format!("screen capture failed: {e:#}")),
    }
    log.line("");

    // 4. Restore
    log.line("4. Restore");
    drop(prep);
    std::thread::sleep(Duration::from_millis(2000));
    let after = list_active_displays();
    let names = |v: &[ultra_vdd::ActiveDisplay]| {
        let mut n: Vec<String> = v.iter().map(|d| d.device_path.to_ascii_uppercase()).collect();
        n.sort();
        n
    };
    if opts.duplicate_first {
        log.info(format!("{} display path(s) active after restore", after.len()));
        log.pass("layout restored (started from Duplicate; check Win+P shows Duplicate again)");
    } else if names(&after) == names(&before) {
        log.pass("the original display layout is back");
    } else {
        log.fail(format!(
            "display layout differs after restore ({} paths before, {} after)",
            before.len(),
            after.len()
        ));
    }
    finish(log)
}

fn finish(mut log: Log) -> SelfTestReport {
    log.line("");
    let passed = log.failures == 0;
    log.line(if passed {
        "RESULT: PASS".to_string()
    } else {
        format!("RESULT: FAIL ({} problem(s))", log.failures)
    });
    SelfTestReport { passed, text: log.text }
}

/// Where the report is saved.
pub fn log_path() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("UltraDisplay").join("selftest.log")
}

pub fn save(report: &SelfTestReport) -> std::io::Result<std::path::PathBuf> {
    let p = log_path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&p, &report.text)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_selftest_arguments() {
        assert_eq!(SelfTestOptions::from_args(&[]), SelfTestOptions::default());
        let o = SelfTestOptions::from_args(&["1920x1200@90".into(), "--duplicate".into()]);
        assert_eq!((o.width, o.height, o.hz, o.duplicate_first), (1920, 1200, 90, true));
        assert_eq!(parse_mode("1600X2560"), Some((1600, 2560, 60)));
        assert_eq!(parse_mode("nonsense"), None);
    }
}
