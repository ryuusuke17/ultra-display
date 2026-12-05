use std::path::{Path, PathBuf};

/// Default location; the driver may point elsewhere via the `VDDPATH` registry value.
pub const VDD_SETTINGS_PATH: &str = r"C:\VirtualDisplayDriver\vdd_settings.xml";

/// Resolves the settings file the running driver actually reads.
pub fn vdd_settings_path() -> PathBuf {
    match crate::device::registry_vdd_path() {
        Some(p) if p.to_ascii_lowercase().ends_with(".xml") => PathBuf::from(p),
        Some(dir) => Path::new(&dir).join("vdd_settings.xml"),
        None => PathBuf::from(VDD_SETTINGS_PATH),
    }
}

fn has_mode(existing: &str, width: u32, height: u32, hz: u32) -> bool {
    let w_tag = format!("<width>{width}</width>");
    let h_tag = format!("<height>{height}</height>");
    let hz_tag = format!("<refresh_rate>{hz}</refresh_rate>");
    existing.split("<resolution>").skip(1).any(|block| {
        let section = block.split("</resolution>").next().unwrap_or("");
        section.contains(&w_tag) && section.contains(&h_tag) && section.contains(&hz_tag)
    })
}

/// Adds `width x height @ hz` to the `<resolutions>` list if it is missing.
/// Existing settings are always preserved; a minimal file is only generated when empty.
pub fn ensure_vdd_resolution_xml(existing: &str, width: u32, height: u32, hz: u32) -> String {
    if existing.trim().is_empty() {
        return format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<vdd_settings>
  <monitors>
    <count>1</count>
  </monitors>
  <gpu>
    <friendlyname>default</friendlyname>
  </gpu>
  <global>
    <g_refresh_rate>60</g_refresh_rate>
    <g_refresh_rate>{hz}</g_refresh_rate>
  </global>
  <resolutions>
    <resolution>
      <width>{width}</width>
      <height>{height}</height>
      <refresh_rate>{hz}</refresh_rate>
    </resolution>
  </resolutions>
</vdd_settings>
"#
        );
    }
    if has_mode(existing, width, height, hz) {
        return existing.to_string();
    }

    let entry = format!(
        "    <resolution>\n      <width>{width}</width>\n      <height>{height}</height>\n      <refresh_rate>{hz}</refresh_rate>\n    </resolution>\n"
    );
    if let Some(pos) = existing.find("</resolutions>") {
        // Insert at the start of the closing tag's line so indentation stays tidy.
        let line_start = existing[..pos].rfind('\n').map(|i| i + 1).unwrap_or(pos);
        let insert_at = if existing[line_start..pos].trim().is_empty() { line_start } else { pos };
        let mut out = existing.to_string();
        out.insert_str(insert_at, &entry);
        return out;
    }
    if let Some(pos) = existing.find("</vdd_settings>") {
        let mut out = existing.to_string();
        out.insert_str(pos, &format!("  <resolutions>\n{entry}  </resolutions>\n"));
        return out;
    }
    existing.to_string()
}

/// Ensures the tablet's mode exists in both orientations. Returns true if the file changed
/// (the driver then needs `RELOAD_DRIVER` to offer the new modes).
pub fn write_vdd_settings(path: &Path, width: u32, height: u32, hz: u32) -> anyhow::Result<bool> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut updated = ensure_vdd_resolution_xml(&existing, width, height, hz);
    if width != height {
        updated = ensure_vdd_resolution_xml(&updated, height, width, hz);
    }
    if updated == existing {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, updated)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_appends_custom_resolution_idempotently() {
        let initial = ensure_vdd_resolution_xml("", 2560, 1600, 120);
        assert!(initial.contains("<width>2560</width>"));
        assert!(initial.contains("<height>1600</height>"));
        assert!(initial.contains("<refresh_rate>120</refresh_rate>"));

        let same = ensure_vdd_resolution_xml(&initial, 2560, 1600, 120);
        assert_eq!(same, initial);

        let added = ensure_vdd_resolution_xml(&same, 1920, 1080, 60);
        assert!(added.contains("<width>2560</width>"));
        assert!(added.contains("<width>1920</width>"));
        assert_eq!(added.matches("</resolutions>").count(), 1);
    }

    #[test]
    fn never_discards_existing_settings() {
        let existing = "<vdd_settings>\n  <monitors><count>2</count></monitors>\n  <iddcx><foo>1</foo></iddcx>\n</vdd_settings>\n";
        let out = ensure_vdd_resolution_xml(existing, 2560, 1600, 120);
        assert!(out.contains("<count>2</count>"));
        assert!(out.contains("<iddcx><foo>1</foo></iddcx>"));
        assert!(out.contains("<resolutions>"));
        assert!(out.contains("<width>2560</width>"));
    }
}
