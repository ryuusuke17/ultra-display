pub mod device;
pub mod display_config;
pub mod pipe_client;
pub mod vdd_installer;
pub mod vdd_settings;

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tracing::{info, warn};
use ultra_capture::MonitorInfo;

pub use device::{
    driver_package_staged, find_vdd_device, is_arm64_secure_boot, VddDevice, VDD_HARDWARE_ID,
};
pub use display_config::{
    apply_monitor_mode, compute_extend_origin, detach_vdd_monitors, list_active_displays,
    list_available_external_targets, list_display_modes, pick_best_mode, set_topology_clone,
    set_topology_extend,
    ActiveDisplay, ExtendPosition, ExternalTarget, ModeOutcome, TopologySnapshot,
};
pub use pipe_client::{
    pipe_available, send_vdd_pipe_command, vdd_ping, vdd_reload_driver, vdd_set_display_count,
    wait_for_pipe, VDD_PIPE_PATH,
};
pub use vdd_installer::{find_bundled_vdd_script, launch_elevated_vdd_install, VddInstallOutcome};
pub use vdd_settings::{ensure_vdd_resolution_xml, vdd_settings_path, write_vdd_settings, VDD_SETTINGS_PATH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VddStatus {
    /// The `Root\MttVDD` device exists and its driver is running.
    pub installed: bool,
    pub device_present: bool,
    /// Device Manager problem code when the device exists but failed to start.
    pub problem_code: Option<u32>,
    /// A MttVDD package is in the Windows driver store.
    pub driver_staged: bool,
    /// Windows code-integrity policy will refuse the driver (ARM64 + Secure Boot, not staged).
    pub blocked_by_policy: bool,
    pub settings_present: bool,
    pub pipe_active: bool,
    /// VDD monitors currently on the desktop.
    pub active_virtual_monitors: usize,
    /// Other non-primary displays (physical monitors, dummy plugs, other virtual displays).
    pub secondary_physical_or_dummy_count: usize,
    /// Connected physical monitors / dummy plugs, including ones in Duplicate or switched off
    /// in the topology. Extend Mode can use any of them without a VDD.
    pub external_available: Vec<String>,
}

impl VddStatus {
    /// The driver device exists but is not running: usually a reboot is pending after install,
    /// or Device Manager reports a problem code.
    pub fn needs_restart(&self) -> bool {
        self.device_present && !self.installed
    }
}

impl VddStatus {
    /// Extend Mode can work: the VDD runs, or a physical monitor / dummy plug is connected.
    pub fn extend_available(&self) -> bool {
        self.installed || !self.external_available.is_empty()
    }
}

pub fn detect_vdd_status(monitors: &[MonitorInfo]) -> VddStatus {
    let dev = find_vdd_device();
    let displays = list_active_displays();
    let active_virtual = displays.iter().filter(|d| d.is_vdd).count();
    let secondary = monitors
        .iter()
        .filter(|m| !m.primary)
        .count()
        .saturating_sub(active_virtual);
    let driver_staged = driver_package_staged();
    VddStatus {
        installed: dev.started,
        device_present: dev.present,
        problem_code: dev.problem_code,
        driver_staged,
        blocked_by_policy: !dev.started && !driver_staged && is_arm64_secure_boot(),
        settings_present: vdd_settings_path().exists(),
        pipe_active: dev.started && pipe_available(VDD_PIPE_PATH),
        active_virtual_monitors: active_virtual,
        secondary_physical_or_dummy_count: secondary,
        external_available: list_available_external_targets()
            .into_iter()
            .map(|t| if t.friendly_name.is_empty() { "External display".into() } else { t.friendly_name })
            .collect(),
    }
}

/// Why Extend Mode could not be set up. `wire_code` is what the client receives.
#[derive(Debug, thiserror::Error)]
pub enum ExtendError {
    #[error("this PC is ARM64 with Secure Boot on; Windows only loads Microsoft-signed display drivers, so the Virtual Display Driver is blocked")]
    DriverBlockedByPolicy,
    #[error("the Virtual Display Driver is not installed{0}")]
    DriverMissing(String),
    #[error("the virtual monitor did not attach: {0}")]
    MonitorNotAttached(String),
    #[error("Windows refused to extend the desktop: {0}")]
    TopologyFailed(String),
}

impl ExtendError {
    pub fn wire_code(&self) -> &'static str {
        match self {
            Self::DriverBlockedByPolicy => "EXTEND_DRIVER_BLOCKED",
            Self::DriverMissing(_) => "EXTEND_NO_DRIVER",
            Self::MonitorNotAttached(_) => "EXTEND_NOT_ATTACHED",
            Self::TopologyFailed(_) => "EXTEND_TOPOLOGY_FAILED",
        }
    }

    /// `CODE: human readable detail`, as sent in `ControlHandshake.error`.
    pub fn wire_error(&self) -> String {
        format!("{}: {}", self.wire_code(), self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtendTargetKind {
    /// The MttVDD virtual monitor, sized to the tablet.
    VirtualDisplay,
    /// An existing physical monitor or HDMI/USB-C dummy plug, captured as-is.
    ExternalDisplay,
}

/// Restores the desktop layout captured before Extend Mode changed it, when dropped.
/// Call `keep()` to leave the extended layout in place instead.
pub struct ExtendGuard {
    snapshot: Option<TopologySnapshot>,
    armed: bool,
}

impl ExtendGuard {
    fn new(snapshot: Option<TopologySnapshot>) -> Self {
        Self { snapshot, armed: true }
    }

    /// Leave the current (extended) layout as it is.
    pub fn keep(mut self) {
        self.armed = false;
    }

    /// Hand the saved layout to the next extend session without restoring in between.
    fn into_snapshot(mut self) -> Option<TopologySnapshot> {
        self.armed = false;
        self.snapshot.take()
    }
}

impl Drop for ExtendGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Some(snapshot) = &self.snapshot {
            if let Err(e) = snapshot.restore() {
                warn!(err = %e, "could not restore the display layout after Extend Mode");
            }
        }
    }
}

pub struct ExtendPreparation {
    pub target_monitor_index: usize,
    /// GDI/DXGI name of the extended monitor, e.g. `\\.\DISPLAY5`.
    pub target_name: String,
    pub kind: ExtendTargetKind,
    pub mode: Option<ModeOutcome>,
    /// Non-fatal problems worth showing in the host UI.
    pub notes: Vec<String>,
    pub monitors: Vec<MonitorInfo>,
    pub guard: ExtendGuard,
}

#[derive(Debug, Clone, Copy)]
pub struct ExtendRequest {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub position: ExtendPosition,
    /// Fall back to an existing physical monitor / dummy plug when no VDD is usable.
    pub allow_external: bool,
}

/// The VDD monitor when it has its own desktop area. A VDD path that shares its GDI source with
/// another display (Win+P "Duplicate") is skipped: its GDI name is the primary's, so changing its
/// mode or capturing it would hit the primary monitor.
fn find_vdd_display() -> Option<ActiveDisplay> {
    pick_extended_vdd(&list_active_displays())
}

fn pick_extended_vdd(displays: &[ActiveDisplay]) -> Option<ActiveDisplay> {
    displays
        .iter()
        .filter(|d| d.is_vdd)
        .find(|d| displays.iter().filter(|o| o.gdi_name.eq_ignore_ascii_case(&d.gdi_name)).count() == 1)
        .cloned()
}

fn any_vdd_active() -> bool {
    list_active_displays().iter().any(|d| d.is_vdd)
}

fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn wait_for_vdd_display(timeout: Duration) -> Option<ActiveDisplay> {
    let mut found = None;
    wait_until(timeout, || {
        found = find_vdd_display();
        found.is_some()
    });
    found
}

/// Reload the driver and wait for it to really restart: the old VDD path keeps answering for a
/// moment after `RELOAD_DRIVER`, so wait for it to go away (if it was there) before waiting for
/// the reloaded monitor, then for the control pipe to come back.
fn reload_and_wait(notes: &mut Vec<String>) {
    let was_active = any_vdd_active();
    if let Err(e) = vdd_reload_driver(VDD_PIPE_PATH) {
        notes.push(format!("Driver reload failed: {e}"));
        return;
    }
    if was_active && !wait_until(Duration::from_millis(2500), || !any_vdd_active()) {
        info!("virtual monitor stayed attached through the driver reload");
    }
    let _ = wait_for_pipe(VDD_PIPE_PATH, Duration::from_millis(3000));
}

/// DXGI can lag a moment behind a topology change; wait for `name` to show up.
fn wait_for_dxgi_output(name: &str, timeout: Duration) -> Option<Vec<MonitorInfo>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(mons) = ultra_capture::enumerate_monitors() {
            if mons.iter().any(|m| m.name.eq_ignore_ascii_case(name)) {
                return Some(mons);
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Makes a second monitor available for the tablet and returns which DXGI output to capture.
///
/// With the VDD running: ensure the tablet's mode is in `vdd_settings.xml` (reloading the driver
/// if it changed), attach the virtual monitor, extend the desktop, then set its mode and position.
/// Without it: optionally fall back to an existing external display. Any layout change is undone
/// when the returned guard (or, on error, the internal one) is dropped.
pub fn prepare_extend_display(
    req: ExtendRequest,
    previous: Option<ExtendGuard>,
) -> Result<ExtendPreparation, ExtendError> {
    let w = (req.width & !1).max(640);
    let h = (req.height & !1).max(360);
    let hz = req.hz.clamp(30, 144);

    let snapshot = match previous.and_then(ExtendGuard::into_snapshot) {
        Some(s) => Some(s),
        None => match TopologySnapshot::capture() {
            Ok(s) => Some(s),
            Err(e) => {
                warn!(err = %e, "could not save display layout; it will not be restored");
                None
            }
        },
    };
    let guard = ExtendGuard::new(snapshot);
    let mut notes = Vec::new();
    let dev = find_vdd_device();

    if dev.started {
        let settings = vdd_settings_path();
        let changed = match write_vdd_settings(&settings, w, h, hz) {
            Ok(c) => c,
            Err(e) => {
                notes.push(format!("Could not add {w}x{h}@{hz} to {}: {e}", settings.display()));
                false
            }
        };
        let pipe = pipe_available(VDD_PIPE_PATH);
        let mut topo_err: Option<String> = None;

        if changed && pipe {
            info!(w, h, hz, "new mode added to vdd_settings.xml; reloading driver");
            reload_and_wait(&mut notes);
        } else if changed {
            notes.push(
                "The display driver is not listening for commands, so the new resolution only                  takes effect after restarting the PC"
                    .into(),
            );
        }

        // A cold driver restart (WUDFHost) can take several seconds on x64.
        let mut vdd = wait_for_vdd_display(Duration::from_millis(if changed { 6000 } else { 1000 }));
        if vdd.is_none() {
            // Also covers a VDD in Duplicate with the primary: extending gives it its own area.
            if let Err(e) = set_topology_extend() {
                topo_err = Some(e.to_string());
            }
            vdd = wait_for_vdd_display(Duration::from_millis(1500));
        }
        if vdd.is_none() && wait_for_pipe(VDD_PIPE_PATH, Duration::from_millis(1500)) {
            // Monitor count may be 0 in the XML; ask for one (the driver reloads itself).
            match vdd_set_display_count(VDD_PIPE_PATH, 1) {
                Ok(()) => {
                    let _ = wait_for_pipe(VDD_PIPE_PATH, Duration::from_millis(3000));
                }
                Err(e) => notes.push(format!("SETDISPLAYCOUNT failed: {e}")),
            }
            vdd = wait_for_vdd_display(Duration::from_millis(6000));
            if vdd.is_none() {
                if let Err(e) = set_topology_extend() {
                    topo_err = Some(e.to_string());
                }
                vdd = wait_for_vdd_display(Duration::from_millis(1500));
            }
        }

        let Some(vdd) = vdd else {
            return Err(match topo_err {
                Some(e) => ExtendError::TopologyFailed(e),
                None => ExtendError::MonitorNotAttached(
                    "the driver is running but no virtual monitor appeared on the desktop".into(),
                ),
            });
        };

        let Some(monitors) = wait_for_dxgi_output(&vdd.gdi_name, Duration::from_millis(3000)) else {
            return Err(ExtendError::MonitorNotAttached(format!(
                "{} is active but DXGI does not list it",
                vdd.gdi_name
            )));
        };
        let mut mode = None;
        if let Some(primary) = monitors.iter().find(|m| m.primary) {
            let (x, y) = compute_extend_origin(primary, w, h, req.position);
            match apply_monitor_mode(&vdd.gdi_name, x, y, w, h, hz) {
                Ok(outcome) => {
                    if outcome != ModeOutcome::Exact {
                        notes.push(format!(
                            "{w}x{h}@{hz} was not accepted; using {}",
                            if outcome == ModeOutcome::SixtyHz { "60 Hz" } else { "the driver's current mode" }
                        ));
                    }
                    mode = Some(outcome);
                }
                Err(e) => notes.push(format!("Could not set the virtual monitor's mode: {e}")),
            }
        }

        // A mode change can re-create the monitor under a new GDI name; look it up again.
        let vdd = wait_for_vdd_display(Duration::from_millis(1500)).unwrap_or(vdd);
        let monitors = wait_for_dxgi_output(&vdd.gdi_name, Duration::from_millis(3000))
            .unwrap_or(monitors);
        let Some(target) = monitors
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(&vdd.gdi_name))
        else {
            return Err(ExtendError::MonitorNotAttached(format!(
                "{} disappeared after setting its mode",
                vdd.gdi_name
            )));
        };
        info!(name = %target.name, w = target.width, h = target.height, "extend target: virtual display");
        return Ok(ExtendPreparation {
            target_monitor_index: target.index,
            target_name: target.name.clone(),
            kind: ExtendTargetKind::VirtualDisplay,
            mode,
            notes,
            monitors,
            guard,
        });
    }

    if req.allow_external {
        if let Some(prep) = find_external_display(&req, w, h, hz, &mut notes)? {
            return Ok(ExtendPreparation { notes, guard, ..prep });
        }
    }

    if !dev.started && !driver_package_staged() && is_arm64_secure_boot() {
        return Err(ExtendError::DriverBlockedByPolicy);
    }
    Err(ExtendError::DriverMissing(match (dev.present, dev.problem_code) {
        (true, Some(code)) => format!(
            " (device present, Device Manager problem code {code}; restart the PC or reinstall the driver)"
        ),
        (true, None) => " (device present but not started; restart the PC to finish installing it)".into(),
        _ => String::new(),
    }))
}

/// A physical monitor or dummy plug that is (or can be made) part of the extended desktop.
/// Its mode is switched to the one closest to the tablet's and it is placed at `req.position`;
/// the caller's guard puts the original layout and mode back.
fn find_external_display(
    req: &ExtendRequest,
    w: u32,
    h: u32,
    hz: u32,
    notes: &mut Vec<String>,
) -> Result<Option<ExtendPreparation>, ExtendError> {
    if list_available_external_targets().is_empty() {
        return Ok(None);
    }
    let mut topo_err = None;
    let Some(found) = find_external_display_as_is(&mut topo_err) else {
        return match topo_err {
            Some(e) => Err(ExtendError::TopologyFailed(e)),
            None => Ok(None),
        };
    };
    let mut prep = found;

    let modes = list_display_modes(&prep.target_name);
    let current = prep
        .monitors
        .iter()
        .find(|m| m.index == prep.target_monitor_index)
        .map(|m| (m.width, m.height))
        .unwrap_or((w, h));
    let (mw, mh, mhz) = pick_best_mode(&modes, w, h, hz).unwrap_or((current.0, current.1, hz));
    let primary = prep.monitors.iter().find(|m| m.primary).cloned();
    if let Some(primary) = primary {
        let (x, y) = compute_extend_origin(&primary, mw, mh, req.position);
        match apply_monitor_mode(&prep.target_name, x, y, mw, mh, mhz) {
            Ok(outcome) => {
                prep.mode = Some(outcome);
                if (mw, mh) != (w, h) {
                    notes.push(format!(
                        "{} has no {w}x{h} mode; using {mw}x{mh}@{mhz}",
                        prep.target_name
                    ));
                } else if outcome != ModeOutcome::Exact {
                    notes.push(format!("{mw}x{mh}@{mhz} was not accepted; using a fallback mode"));
                }
            }
            Err(e) => notes.push(format!("Could not change {}'s mode: {e}", prep.target_name)),
        }
        if let Some(mons) = wait_for_dxgi_output(&prep.target_name, Duration::from_millis(1500)) {
            if let Some(t) = mons.iter().find(|m| m.name.eq_ignore_ascii_case(&prep.target_name)) {
                prep.target_monitor_index = t.index;
            }
            prep.monitors = mons;
        }
    }
    if let Some(t) = prep.monitors.iter().find(|m| m.index == prep.target_monitor_index) {
        notes.push(format!(
            "No virtual display driver; extending onto existing display {} ({}x{})",
            t.name, t.width, t.height
        ));
    }
    Ok(Some(prep))
}

fn find_external_display_as_is(topo_err: &mut Option<String>) -> Option<ExtendPreparation> {
    let pick = |displays: &[ActiveDisplay], mons: &[MonitorInfo]| -> Option<MonitorInfo> {
        displays
            .iter()
            .filter(|d| !d.is_vdd && !d.internal && !d.indirect)
            .find_map(|d| {
                mons.iter()
                    .find(|m| !m.primary && m.name.eq_ignore_ascii_case(&d.gdi_name))
                    .cloned()
            })
    };

    let mons = ultra_capture::enumerate_monitors().ok()?;
    let mut found = pick(&list_active_displays(), &mons);
    let mut monitors = mons;
    if found.is_none() {
        // A dummy plug in Duplicate / second-screen-only shows up once the desktop is extended.
        if let Err(e) = set_topology_extend() {
            *topo_err = Some(e.to_string());
            return None;
        }
        // DXGI lags the topology change a little; poll instead of a fixed sleep.
        let deadline = Instant::now() + Duration::from_millis(2000);
        loop {
            std::thread::sleep(Duration::from_millis(150));
            monitors = ultra_capture::enumerate_monitors().ok()?;
            found = pick(&list_active_displays(), &monitors);
            if found.is_some() || Instant::now() >= deadline {
                break;
            }
        }
        if found.is_none() {
            *topo_err = Some("the external display did not join the extended desktop".into());
        }
    }
    let target = found?;
    info!(name = %target.name, w = target.width, h = target.height, "extend target: existing external display");
    Some(ExtendPreparation {
        target_monitor_index: target.index,
        target_name: target.name.clone(),
        kind: ExtendTargetKind::ExternalDisplay,
        mode: None,
        notes: Vec::new(),
        monitors,
        guard: ExtendGuard::new(None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extend_errors_map_to_stable_wire_codes() {
        assert_eq!(ExtendError::DriverBlockedByPolicy.wire_code(), "EXTEND_DRIVER_BLOCKED");
        assert_eq!(ExtendError::DriverMissing(String::new()).wire_code(), "EXTEND_NO_DRIVER");
        assert_eq!(ExtendError::MonitorNotAttached("x".into()).wire_code(), "EXTEND_NOT_ATTACHED");
        assert_eq!(ExtendError::TopologyFailed("x".into()).wire_code(), "EXTEND_TOPOLOGY_FAILED");
        let wire = ExtendError::DriverBlockedByPolicy.wire_error();
        assert!(wire.starts_with("EXTEND_DRIVER_BLOCKED: "));
        assert!(wire.contains("Secure Boot"));
    }

    /// Read-only probe of this machine: `cargo test -p ultra-vdd -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_status_probe() {
        let mons = ultra_capture::enumerate_monitors().unwrap_or_default();
        println!("monitors: {mons:#?}");
        println!("active displays: {:#?}", list_active_displays());
        println!("external targets: {:#?}", list_available_external_targets());
        if let Some(d) = list_active_displays().iter().find(|d| !d.internal && !d.is_vdd) {
            println!("modes of {}: {:?}", d.gdi_name, list_display_modes(&d.gdi_name));
        }
        println!("vdd device: {:?}", find_vdd_device());
        println!("status: {:#?}", detect_vdd_status(&mons));
    }

    #[test]
    fn kept_guard_does_not_restore() {
        // A guard without a snapshot is inert either way; keep() must not panic.
        ExtendGuard::new(None).keep();
        assert!(ExtendGuard::new(None).into_snapshot().is_none());
    }

    fn display(gdi: &str, vdd: bool) -> ActiveDisplay {
        ActiveDisplay {
            gdi_name: gdi.into(),
            friendly_name: String::new(),
            device_path: String::new(),
            edid_manufacturer: 0,
            edid_product: 0,
            indirect: vdd,
            internal: !vdd,
            is_vdd: vdd,
        }
    }

    #[test]
    fn duplicated_vdd_is_never_picked() {
        // Win+P Duplicate: the VDD shares \\.\DISPLAY1 with the laptop panel.
        let dup = [display(r"\\.\DISPLAY1", false), display(r"\\.\DISPLAY1", true)];
        assert!(pick_extended_vdd(&dup).is_none());
        let ext = [display(r"\\.\DISPLAY1", false), display(r"\\.\DISPLAY3", true)];
        assert_eq!(pick_extended_vdd(&ext).unwrap().gdi_name, r"\\.\DISPLAY3");
        assert!(pick_extended_vdd(&[display(r"\\.\DISPLAY1", false)]).is_none());
    }
}
