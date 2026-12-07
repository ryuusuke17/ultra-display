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
        let refresh_tags = if hz == 60 {
            "    <g_refresh_rate>60</g_refresh_rate>
".to_string()
        } else {
            format!("    <g_refresh_rate>60</g_refresh_rate>
    <g_refresh_rate>{hz}</g_refresh_rate>
")
        };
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
{refresh_tags}  </global>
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
}

/// Reads the settings file. `Ok(None)` only when it does not exist; any other error is returned
/// so a locked or unreadable file is never mistaken for an empty one and overwritten.
fn read_settings(path: &Path) -> anyhow::Result<Option<(String, TextEncoding)>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => anyhow::bail!("cannot read {}: {e}", path.display()),
    };
    Ok(Some(decode_settings(&bytes)?))
}

fn decode_settings(bytes: &[u8]) -> anyhow::Result<(String, TextEncoding)> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return Ok((String::from_utf16(&units)?, TextEncoding::Utf16Le));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Ok((String::from_utf8(rest.to_vec())?, TextEncoding::Utf8Bom));
    }
    Ok((String::from_utf8(bytes.to_vec())?, TextEncoding::Utf8))
}

fn encode_settings(text: &str, enc: TextEncoding) -> Vec<u8> {
    match enc {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        TextEncoding::Utf16Le => {
            let mut out = vec![0xFF, 0xFE];
            out.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
            out
        }
    }
}

/// Ensures the tablet's mode exists in both orientations. Returns true if the file changed
/// (the driver then needs `RELOAD_DRIVER` to offer the new modes). The file keeps its encoding.
pub fn write_vdd_settings(path: &Path, width: u32, height: u32, hz: u32) -> anyhow::Result<bool> {
    let (existing, enc) = read_settings(path)?.unwrap_or((String::new(), TextEncoding::Utf8));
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
    std::fs::write(path, encode_settings(&updated, enc))?;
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

    #[test]
    fn template_has_no_duplicate_refresh_tag_at_60hz() {
        let xml = ensure_vdd_resolution_xml("", 1920, 1080, 60);
        assert_eq!(xml.matches("<g_refresh_rate>60</g_refresh_rate>").count(), 1);
        let xml = ensure_vdd_resolution_xml("", 1920, 1080, 120);
        assert!(xml.contains("<g_refresh_rate>120</g_refresh_rate>"));
    }

    #[test]
    fn keeps_utf16_and_bom_files_intact() {
        let dir = std::env::temp_dir().join(format!("ultra-vdd-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("vdd_settings.xml");
        let original = "<vdd_settings>
  <iddcx><hdr>1</hdr></iddcx>
</vdd_settings>
";
        std::fs::write(&p, encode_settings(original, TextEncoding::Utf16Le)).unwrap();
        assert!(write_vdd_settings(&p, 2560, 1600, 120).unwrap());
        let (text, enc) = decode_settings(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(enc, TextEncoding::Utf16Le);
        assert!(text.contains("<iddcx><hdr>1</hdr></iddcx>"));
        assert!(text.contains("<width>1600</width>"));
        assert!(!write_vdd_settings(&p, 2560, 1600, 120).unwrap());

        std::fs::write(&p, encode_settings(original, TextEncoding::Utf8Bom)).unwrap();
        assert!(write_vdd_settings(&p, 1920, 1200, 60).unwrap());
        assert!(std::fs::read(&p).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_settings_are_an_error_not_an_empty_file() {
        // A directory at the settings path cannot be read as a file.
        let dir = std::env::temp_dir().join(format!("ultra-vdd-dir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(write_vdd_settings(&dir, 2560, 1600, 120).is_err());
        assert!(dir.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
        // Invalid UTF-8 is also refused rather than replaced.
        assert!(decode_settings(&[0x3C, 0xFF, 0xFE, 0x00, 0x80]).is_err());
    }
}
