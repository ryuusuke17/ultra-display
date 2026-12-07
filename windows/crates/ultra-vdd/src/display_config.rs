use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use ultra_capture::MonitorInfo;
use windows::core::PCWSTR;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig, SetDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS, SDC_ALLOW_CHANGES, SDC_APPLY, SDC_SAVE_TO_DATABASE,
    SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_USE_SUPPLIED_DISPLAY_CONFIG,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LUID, POINTL};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_UPDATEREGISTRY, DEVMODEW,
    DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, DM_POSITION,
    ENUM_CURRENT_SETTINGS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtendPosition {
    Right,
    Left,
    Above,
    Below,
}

impl ExtendPosition {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Self::Left,
            "above" | "top" => Self::Above,
            "below" | "bottom" => Self::Below,
            _ => Self::Right,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Left => "left",
            Self::Above => "above",
            Self::Below => "below",
        }
    }
}

pub fn compute_extend_origin(
    primary: &MonitorInfo,
    ext_w: u32,
    ext_h: u32,
    pos: ExtendPosition,
) -> (i32, i32) {
    match pos {
        ExtendPosition::Right => (primary.left + primary.width as i32, primary.top),
        ExtendPosition::Left => (primary.left - ext_w as i32, primary.top),
        ExtendPosition::Above => (primary.left, primary.top - ext_h as i32),
        ExtendPosition::Below => (primary.left, primary.top + primary.height as i32),
    }
}

/// One active display path as Windows' display configuration sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveDisplay {
    /// GDI source name, e.g. `\\.\DISPLAY3` — matches DXGI `MonitorInfo::name`.
    pub gdi_name: String,
    pub friendly_name: String,
    pub device_path: String,
    pub edid_manufacturer: u16,
    pub edid_product: u16,
    pub indirect: bool,
    pub internal: bool,
    pub is_vdd: bool,
}

/// Decodes a packed EDID manufacturer ID (3 letters, 5 bits each, big-endian).
pub fn decode_edid_manufacturer(be: u16) -> String {
    [(be >> 10) & 0x1f, (be >> 5) & 0x1f, be & 0x1f]
        .iter()
        .map(|&c| if (1..=26).contains(&c) { (b'A' + c as u8 - 1) as char } else { '?' })
        .collect()
}

/// True if a display target belongs to the MttVDD virtual monitor.
/// Its default EDID is manufacturer `MTT`, product `0x1337`, name "VDD by MTT".
pub fn is_vdd_target(edid_mfg: u16, friendly_name: &str, device_path: &str) -> bool {
    // DisplayConfig reports the raw EDID bytes read little-endian; accept either order.
    let mfg_match = decode_edid_manufacturer(edid_mfg) == "MTT"
        || decode_edid_manufacturer(edid_mfg.swap_bytes()) == "MTT";
    let path = device_path.to_ascii_uppercase();
    let name = friendly_name.to_ascii_uppercase();
    mfg_match || path.contains("MTT1337") || name.contains("VDD BY MTT")
}

fn query_active_config() -> anyhow::Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    query_config(QDC_ONLY_ACTIVE_PATHS)
}

fn query_config(
    flags: windows::Win32::Devices::Display::QUERY_DISPLAY_CONFIG_FLAGS,
) -> anyhow::Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    for _ in 0..4 {
        let (mut n_paths, mut n_modes) = (0u32, 0u32);
        let rc = unsafe { GetDisplayConfigBufferSizes(flags, &mut n_paths, &mut n_modes) };
        if rc != ERROR_SUCCESS {
            anyhow::bail!("GetDisplayConfigBufferSizes failed: {}", rc.0);
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); n_modes as usize];
        let rc = unsafe {
            QueryDisplayConfig(
                flags,
                &mut n_paths,
                paths.as_mut_ptr(),
                &mut n_modes,
                modes.as_mut_ptr(),
                None,
            )
        };
        if rc == ERROR_INSUFFICIENT_BUFFER {
            continue; // topology changed between the two calls
        }
        if rc != ERROR_SUCCESS {
            anyhow::bail!("QueryDisplayConfig failed: {}", rc.0);
        }
        paths.truncate(n_paths as usize);
        modes.truncate(n_modes as usize);
        return Ok((paths, modes));
    }
    anyhow::bail!("QueryDisplayConfig kept changing")
}

fn describe_path(path: &DISPLAYCONFIG_PATH_INFO) -> Option<ActiveDisplay> {
    unsafe {
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        target.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
        target.header.adapterId = path.targetInfo.adapterId;
        target.header.id = path.targetInfo.id;
        if DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
            return None;
        }

        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        source.header.adapterId = path.sourceInfo.adapterId;
        source.header.id = path.sourceInfo.id;
        if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
            return None;
        }

        let friendly_name = utf16_slice_to_string(&target.monitorFriendlyDeviceName);
        let device_path = utf16_slice_to_string(&target.monitorDevicePath);
        let tech = path.targetInfo.outputTechnology;
        Some(ActiveDisplay {
            gdi_name: utf16_slice_to_string(&source.viewGdiDeviceName),
            is_vdd: is_vdd_target(target.edidManufactureId, &friendly_name, &device_path),
            friendly_name,
            device_path,
            edid_manufacturer: target.edidManufactureId,
            edid_product: target.edidProductCodeId,
            indirect: tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED
                || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL,
            internal: tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        })
    }
}

/// Lists the displays that are currently part of the desktop.
pub fn list_active_displays() -> Vec<ActiveDisplay> {
    match query_active_config() {
        Ok((paths, _)) => paths.iter().filter_map(describe_path).collect(),
        Err(e) => {
            warn!(err = %e, "could not query display configuration");
            Vec::new()
        }
    }
}

/// A physical monitor or dummy plug that is connected, whether or not it is on the desktop
/// (it may be in Duplicate or "PC screen only").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTarget {
    pub friendly_name: String,
    pub device_path: String,
    /// It already has its own desktop area (not duplicated, not off).
    pub extended: bool,
}

/// Connected external (non-internal, non-indirect, non-VDD) display targets.
pub fn list_available_external_targets() -> Vec<ExternalTarget> {
    let Ok((paths, _)) = query_config(QDC_ALL_PATHS) else {
        return Vec::new();
    };
    let active = list_active_displays();
    let mut seen: Vec<(i32, u32, u32)> = Vec::new();
    let mut out = Vec::new();
    for p in &paths {
        let t = &p.targetInfo;
        if !t.targetAvailable.as_bool()
            || t.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
            || t.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED
            || t.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL
        {
            continue;
        }
        let key = (t.adapterId.HighPart, t.adapterId.LowPart, t.id);
        if seen.contains(&key) {
            continue;
        }
        let Some((friendly_name, device_path, edid_mfg)) = describe_target(p) else {
            continue;
        };
        if is_vdd_target(edid_mfg, &friendly_name, &device_path) {
            continue;
        }
        seen.push(key);
        // Extended = active and not sharing its GDI source with another active display.
        let extended = active
            .iter()
            .find(|d| d.device_path.eq_ignore_ascii_case(&device_path))
            .map(|d| active.iter().filter(|o| o.gdi_name == d.gdi_name).count() == 1)
            .unwrap_or(false);
        out.push(ExternalTarget { friendly_name, device_path, extended });
    }
    out
}

fn describe_target(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(String, String, u16)> {
    unsafe {
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        target.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
        target.header.adapterId = path.targetInfo.adapterId;
        target.header.id = path.targetInfo.id;
        if DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
            return None;
        }
        Some((
            utf16_slice_to_string(&target.monitorFriendlyDeviceName),
            utf16_slice_to_string(&target.monitorDevicePath),
            target.edidManufactureId,
        ))
    }
}

/// Every mode the display at `device_name` (an active GDI source) reports: `(w, h, hz)`.
pub fn list_display_modes(device_name: &str) -> Vec<(u32, u32, u32)> {
    let wide_name: Vec<u16> = device_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut out = Vec::new();
    let mut i = 0u32;
    loop {
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let ok = unsafe {
            EnumDisplaySettingsW(
                PCWSTR(wide_name.as_ptr()),
                windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(i),
                &mut dm,
            )
        };
        if !ok.as_bool() || i > 4096 {
            break;
        }
        let m = (dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency);
        if !out.contains(&m) {
            out.push(m);
        }
        i += 1;
    }
    out
}

/// Picks the mode that best fits a `w x h @ hz` tablet (landscape or portrait):
/// exact size first; then, among sizes with at least half the tablet's pixels, the same aspect
/// ratio, else the closest aspect (largest area not above the tablet's, else the smallest above);
/// within a size the highest refresh <= `hz`.
pub fn pick_best_mode(modes: &[(u32, u32, u32)], w: u32, h: u32, hz: u32) -> Option<(u32, u32, u32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let want_aspect = w as f64 / h as f64;
    let want_area = w as u64 * h as u64;
    let hz_cap = hz.max(30);
    // Only sizes with the same orientation as the request.
    let sizes: Vec<(u32, u32)> = {
        let mut s: Vec<(u32, u32)> = modes
            .iter()
            .filter(|m| m.0 >= 640 && m.1 >= 360 && (m.0 >= m.1) == (w >= h))
            .map(|m| (m.0, m.1))
            .collect();
        s.sort();
        s.dedup();
        s
    };
    let size_key = |&(mw, mh): &(u32, u32)| {
        let aspect_err = ((mw as f64 / mh as f64) - want_aspect).abs();
        let area = mw as u64 * mh as u64;
        let exact = mw == w && mh == h;
        let same_aspect = aspect_err < 0.01;
        // Under half the tablet's pixels looks soft; only a last resort.
        let too_small = area * 2 < want_area;
        // Lower is better.
        (
            !exact,
            too_small,
            !same_aspect,
            if same_aspect { 0 } else { (aspect_err * 1000.0) as u64 },
            area > want_area,
            if area > want_area { area - want_area } else { want_area - area },
        )
    };
    let (bw, bh) = *sizes.iter().min_by_key(|s| size_key(s))?;
    let refresh = modes
        .iter()
        .filter(|m| m.0 == bw && m.1 == bh)
        .map(|m| m.2)
        .filter(|&r| r > 1 && r <= hz_cap)
        .max()
        .or_else(|| modes.iter().filter(|m| m.0 == bw && m.1 == bh).map(|m| m.2).min())?;
    Some((bw, bh, refresh))
}

pub fn set_topology_extend() -> anyhow::Result<()> {
    let rc = unsafe { SetDisplayConfig(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY) };
    if rc != 0 {
        anyhow::bail!("SetDisplayConfig(SDC_TOPOLOGY_EXTEND) failed with code {rc}");
    }
    Ok(())
}

/// Win+P "Duplicate". Only used by the host self-test to check the Duplicate guard.
pub fn set_topology_clone() -> anyhow::Result<()> {
    let rc = unsafe { SetDisplayConfig(None, None, SDC_TOPOLOGY_CLONE | SDC_APPLY) };
    if rc != 0 {
        anyhow::bail!("SetDisplayConfig(SDC_TOPOLOGY_CLONE) failed with code {rc}");
    }
    Ok(())
}

/// The desktop layout before Extend Mode touched it, so it can be put back exactly.
#[derive(Clone)]
pub struct TopologySnapshot {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    /// Monitor device path of each saved path's target, used to remap adapter LUIDs that
    /// changed meanwhile (an IddCx driver reload re-creates its adapter).
    target_paths: Vec<String>,
    /// The VDD monitor was already on the desktop before we started.
    pub had_vdd: bool,
}

fn luid_key(l: LUID) -> (i32, u32) {
    (l.HighPart, l.LowPart)
}

impl TopologySnapshot {
    pub fn capture() -> anyhow::Result<Self> {
        let (paths, modes) = query_active_config()?;
        let described: Vec<Option<ActiveDisplay>> = paths.iter().map(describe_path).collect();
        let had_vdd = described.iter().flatten().any(|d| d.is_vdd);
        let target_paths = described
            .into_iter()
            .map(|d| d.map(|d| d.device_path).unwrap_or_default())
            .collect();
        Ok(Self { paths, modes, target_paths, had_vdd })
    }

    pub fn path_count(&self) -> usize {
        self.paths.len()
    }

    /// Puts the saved layout (positions, resolutions, active monitors) back.
    /// If the VDD adapter was re-created meanwhile the saved paths can be stale; then
    /// fall back to just taking the VDD monitor off the desktop (if it wasn't there before).
    pub fn restore(&self) -> anyhow::Result<()> {
        let apply = |paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]| unsafe {
            SetDisplayConfig(
                Some(paths),
                Some(modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE,
            )
        };
        let rc = apply(&self.paths, &self.modes);
        if rc == 0 {
            info!(paths = self.paths.len(), "restored display topology");
            return Ok(());
        }
        warn!(code = rc, "restoring saved display topology failed; remapping adapters");
        if let Some((paths, modes)) = self.remapped() {
            let rc2 = apply(&paths, &modes);
            if rc2 == 0 {
                info!(paths = paths.len(), "restored display topology after remapping adapters");
                return Ok(());
            }
            warn!(code = rc2, "restoring remapped display topology failed");
        }
        if !self.had_vdd {
            return detach_vdd_monitors();
        }
        anyhow::bail!("SetDisplayConfig(restore) failed with code {rc}")
    }
}

impl TopologySnapshot {
    /// The saved layout with adapter LUIDs / target ids updated to the current ones, matched by
    /// monitor device path. `None` if nothing changed or a saved monitor is gone.
    fn remapped(&self) -> Option<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
        let (current, _) = query_config(QDC_ALL_PATHS).ok()?;
        let mut adapter_map: Vec<((i32, u32), LUID)> = Vec::new();
        let mut target_map: Vec<(((i32, u32), u32), u32)> = Vec::new();
        for (saved, dev_path) in self.paths.iter().zip(&self.target_paths) {
            if dev_path.is_empty() {
                continue;
            }
            let now = current.iter().find(|p| {
                describe_target(p)
                    .map(|(_, dp, _)| dp.eq_ignore_ascii_case(dev_path))
                    .unwrap_or(false)
            })?;
            let old = luid_key(saved.targetInfo.adapterId);
            if old != luid_key(now.targetInfo.adapterId) && !adapter_map.iter().any(|(k, _)| *k == old) {
                adapter_map.push((old, now.targetInfo.adapterId));
            }
            target_map.push(((old, saved.targetInfo.id), now.targetInfo.id));
        }
        let changed_target = target_map.iter().any(|((_, o), n)| o != n);
        if adapter_map.is_empty() && !changed_target {
            return None;
        }
        let map_luid = |l: LUID| {
            adapter_map
                .iter()
                .find(|(k, _)| *k == luid_key(l))
                .map(|(_, v)| *v)
                .unwrap_or(l)
        };
        let map_target = |l: LUID, id: u32| {
            target_map
                .iter()
                .find(|((k, i), _)| *k == luid_key(l) && *i == id)
                .map(|(_, n)| *n)
                .unwrap_or(id)
        };
        let mut paths = self.paths.clone();
        for p in &mut paths {
            p.targetInfo.id = map_target(p.targetInfo.adapterId, p.targetInfo.id);
            p.targetInfo.adapterId = map_luid(p.targetInfo.adapterId);
            p.sourceInfo.adapterId = map_luid(p.sourceInfo.adapterId);
        }
        let mut modes = self.modes.clone();
        for m in &mut modes {
            if m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET {
                m.id = map_target(m.adapterId, m.id);
            }
            m.adapterId = map_luid(m.adapterId);
        }
        Some((paths, modes))
    }
}

/// Removes every VDD monitor from the desktop, leaving the other displays as they are.
pub fn detach_vdd_monitors() -> anyhow::Result<()> {
    let (paths, modes) = query_active_config()?;
    let kept: Vec<DISPLAYCONFIG_PATH_INFO> = paths
        .iter()
        .copied()
        .filter(|p| !describe_path(p).map(|d| d.is_vdd).unwrap_or(false))
        .collect();
    if kept.len() == paths.len() {
        return Ok(());
    }
    if kept.is_empty() {
        anyhow::bail!("refusing to detach the only active display");
    }
    let rc = unsafe {
        SetDisplayConfig(
            Some(&kept),
            Some(&modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE,
        )
    };
    if rc != 0 {
        anyhow::bail!("SetDisplayConfig(detach VDD) failed with code {rc}");
    }
    info!("detached virtual monitor from the desktop");
    Ok(())
}

/// What `apply_monitor_mode` managed to set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeOutcome {
    Exact,
    SixtyHz,
    PositionOnly,
}

/// Positions the monitor and sets its resolution/refresh, falling back to 60 Hz and then to
/// position-only (keeping the driver's current mode). Only this one device is touched.
pub fn apply_monitor_mode(
    device_name: &str,
    pos_x: i32,
    pos_y: i32,
    width: u32,
    height: u32,
    hz: u32,
) -> anyhow::Result<ModeOutcome> {
    let wide_name: Vec<u16> = device_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR(wide_name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) };
    if !ok.as_bool() {
        anyhow::bail!("EnumDisplaySettingsW failed for {device_name}");
    }

    let attempts = [
        (ModeOutcome::Exact, hz.max(30)),
        (ModeOutcome::SixtyHz, 60),
        (ModeOutcome::PositionOnly, 0),
    ];
    let mut last_status = DISP_CHANGE_SUCCESSFUL;
    for (outcome, try_hz) in attempts {
        let mut try_dm = dm;
        try_dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: pos_x, y: pos_y };
        try_dm.dmFields |= DM_POSITION;
        if outcome != ModeOutcome::PositionOnly {
            try_dm.dmPelsWidth = width;
            try_dm.dmPelsHeight = height;
            try_dm.dmDisplayFrequency = try_hz;
            try_dm.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        }
        let res = unsafe {
            ChangeDisplaySettingsExW(
                PCWSTR(wide_name.as_ptr()),
                Some(&try_dm),
                None,
                CDS_UPDATEREGISTRY,
                None,
            )
        };
        if res == DISP_CHANGE_SUCCESSFUL {
            return Ok(outcome);
        }
        last_status = res;
    }
    anyhow::bail!("ChangeDisplaySettingsExW failed with status {}", last_status.0)
}

fn utf16_slice_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_extend_origin_for_all_sides() {
        let primary = MonitorInfo {
            index: 0,
            adapter_index: 0,
            output_index: 0,
            name: r"\\.\DISPLAY1".into(),
            left: 0,
            top: 0,
            width: 2560,
            height: 1440,
            primary: true,
        };
        assert_eq!(compute_extend_origin(&primary, 1920, 1200, ExtendPosition::Right), (2560, 0));
        assert_eq!(compute_extend_origin(&primary, 1920, 1200, ExtendPosition::Left), (-1920, 0));
        assert_eq!(compute_extend_origin(&primary, 1920, 1200, ExtendPosition::Above), (0, -1200));
        assert_eq!(compute_extend_origin(&primary, 1920, 1200, ExtendPosition::Below), (0, 1440));
    }

    #[test]
    fn picks_best_dummy_mode_for_tablet() {
        let modes = vec![
            (3840, 2160, 60),
            (3840, 2160, 30),
            (2560, 1600, 60),
            (2560, 1600, 120),
            (2560, 1440, 144),
            (1920, 1200, 60),
            (1920, 1080, 120),
            (1080, 1920, 60),
        ];
        // Exact size, refresh capped at the request.
        assert_eq!(pick_best_mode(&modes, 2560, 1600, 120), Some((2560, 1600, 120)));
        assert_eq!(pick_best_mode(&modes, 2560, 1600, 90), Some((2560, 1600, 60)));
        // Same aspect (16:10) preferred over closer-area 16:9.
        assert_eq!(pick_best_mode(&modes, 2880, 1800, 60), Some((2560, 1600, 60)));
        // No 16:10 at all: closest aspect.
        let wide = vec![(3840, 2160, 60), (1920, 1080, 60)];
        assert_eq!(pick_best_mode(&wide, 2560, 1600, 120), Some((1920, 1080, 60)));
        // Portrait request only matches portrait modes.
        assert_eq!(pick_best_mode(&modes, 1200, 1920, 60), Some((1080, 1920, 60)));
        assert_eq!(pick_best_mode(&[], 2560, 1600, 60), None);
        // HDP-V105 4K dummy: its only 16:10 mode (1440x900) is too small; 1080p@120 wins.
        let dummy = vec![
            (3840, 2160, 60), (3840, 2160, 30), (4096, 2160, 60), (1920, 1080, 60),
            (1920, 1080, 120), (1440, 900, 60), (1280, 720, 60), (1400, 1050, 60),
        ];
        assert_eq!(pick_best_mode(&dummy, 2560, 1600, 120), Some((1920, 1080, 120)));
        assert_eq!(pick_best_mode(&dummy, 1440, 900, 60), Some((1440, 900, 60)));
    }

    #[test]
    fn decodes_edid_manufacturer_ids() {
        // "MTT": M=13, T=20, T=20 -> 0b0_01101_10100_10100
        assert_eq!(decode_edid_manufacturer(0x3694), "MTT");
        // "DEL" (Dell): D=4, E=5, L=12
        assert_eq!(decode_edid_manufacturer(0x10AC), "DEL");
    }

    #[test]
    fn recognises_vdd_targets_only() {
        // Raw little-endian EDID value as DisplayConfig reports it.
        assert!(is_vdd_target(0x9436, "", ""));
        assert!(is_vdd_target(0x3694, "", ""));
        assert!(is_vdd_target(0, "VDD by MTT", ""));
        assert!(is_vdd_target(0, "", r"\\?\DISPLAY#MTT1337#5&abc&0&UID256#{e6f07b5f}"));
        // spacedesk / physical monitors are never picked as the virtual display.
        assert!(!is_vdd_target(0xAC10, "DELL U2720Q", r"\\?\DISPLAY#DEL4321#4&1"));
        assert!(!is_vdd_target(0, "spacedesk", r"\\?\DISPLAY#DTX0001#1"));
    }
}
