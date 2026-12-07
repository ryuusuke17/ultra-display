//! Host preferences saved between runs in `%APPDATA%\UltraDisplay\host.ini` (simple key=value).

use crate::session::{DisplayModeChoice, HostSettings};
use std::path::PathBuf;
use ultra_vdd::ExtendPosition;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Prefs {
    pub theme: ThemeChoice,
    /// The one-time "still running in the tray" notice was shown.
    pub tray_notice_shown: bool,
    pub display_mode: DisplayModeChoice,
    pub extend_position: ExtendPosition,
    pub auto_unload_vdd: bool,
    pub target_fps: u32,
    pub max_bitrate_kbps: u32,
    pub prefer_hevc: bool,
    pub hardware_cursor: bool,
    /// Resolution limit (longest side in pixels, 0 = tablet's choice).
    pub max_long_side: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        let s = HostSettings::default();
        Self {
            theme: ThemeChoice::System,
            tray_notice_shown: false,
            display_mode: s.display_mode,
            extend_position: s.extend_position,
            auto_unload_vdd: s.auto_unload_vdd,
            target_fps: s.target_fps,
            max_bitrate_kbps: s.max_bitrate_kbps,
            prefer_hevc: s.prefer_hevc,
            hardware_cursor: s.hardware_cursor,
            max_long_side: s.max_long_side,
        }
    }
}

fn path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("UltraDisplay").join("host.ini")
}

impl Prefs {
    pub fn load() -> Self {
        std::fs::read_to_string(path()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut p = Self::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let flag = v == "1" || v.eq_ignore_ascii_case("true");
            match k {
                "theme" => p.theme = ThemeChoice::parse(v),
                "tray_notice_shown" => p.tray_notice_shown = flag,
                "display_mode" => {
                    p.display_mode =
                        if v == "extend" { DisplayModeChoice::Extend } else { DisplayModeChoice::Mirror }
                }
                "extend_position" => p.extend_position = ExtendPosition::from_str_lossy(v),
                "auto_unload_vdd" => p.auto_unload_vdd = flag,
                "target_fps" => {
                    if let Ok(n) = v.parse::<u32>() {
                        p.target_fps = n.clamp(30, 144);
                    }
                }
                "max_bitrate_kbps" => {
                    if let Ok(n) = v.parse::<u32>() {
                        p.max_bitrate_kbps = n.clamp(5_000, 100_000);
                    }
                }
                "prefer_hevc" => p.prefer_hevc = flag,
                "hardware_cursor" => p.hardware_cursor = flag,
                "max_long_side" => {
                    if let Ok(n) = v.parse::<u32>() {
                        p.max_long_side = if n == 0 { 0 } else { n.clamp(640, 7680) };
                    }
                }
                _ => {}
            }
        }
        p
    }

    pub fn serialize(&self) -> String {
        format!(
            "theme={}\ntray_notice_shown={}\ndisplay_mode={}\nextend_position={}\nauto_unload_vdd={}\ntarget_fps={}\nmax_bitrate_kbps={}\nprefer_hevc={}\nhardware_cursor={}\nmax_long_side={}\n",
            self.theme.as_str(),
            self.tray_notice_shown as u8,
            if self.display_mode == DisplayModeChoice::Extend { "extend" } else { "mirror" },
            self.extend_position.as_str(),
            self.auto_unload_vdd as u8,
            self.target_fps,
            self.max_bitrate_kbps,
            self.prefer_hevc as u8,
            self.hardware_cursor as u8,
            self.max_long_side,
        )
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.serialize());
    }

    pub fn apply_to(&self, s: &mut HostSettings) {
        s.display_mode = self.display_mode;
        s.extend_position = self.extend_position;
        s.auto_unload_vdd = self.auto_unload_vdd;
        s.target_fps = self.target_fps;
        s.max_bitrate_kbps = self.max_bitrate_kbps;
        s.prefer_hevc = self.prefer_hevc;
        s.hardware_cursor = self.hardware_cursor;
        s.max_long_side = self.max_long_side;
    }

    pub fn capture_from(&mut self, s: &HostSettings) {
        self.display_mode = s.display_mode;
        self.extend_position = s.extend_position;
        self.auto_unload_vdd = s.auto_unload_vdd;
        self.target_fps = s.target_fps;
        self.max_bitrate_kbps = s.max_bitrate_kbps;
        self.prefer_hevc = s.prefer_hevc;
        self.hardware_cursor = s.hardware_cursor;
        self.max_long_side = s.max_long_side;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_clamps() {
        let mut p = Prefs::default();
        p.theme = ThemeChoice::Light;
        p.display_mode = DisplayModeChoice::Extend;
        p.extend_position = ExtendPosition::Above;
        p.target_fps = 90;
        p.max_bitrate_kbps = 30_000;
        p.prefer_hevc = false;
        p.max_long_side = 1920;
        let q = Prefs::parse(&p.serialize());
        assert_eq!(q.max_long_side, 1920);
        assert_eq!(q.theme, ThemeChoice::Light);
        assert_eq!(q.display_mode, DisplayModeChoice::Extend);
        assert_eq!(q.extend_position, ExtendPosition::Above);
        assert_eq!((q.target_fps, q.max_bitrate_kbps, q.prefer_hevc), (90, 30_000, false));
        let r = Prefs::parse("target_fps=999\nmax_bitrate_kbps=1\ngarbage\n");
        assert_eq!((r.target_fps, r.max_bitrate_kbps), (144, 5_000));
        assert_eq!(r.max_long_side, 0);
    }
}
