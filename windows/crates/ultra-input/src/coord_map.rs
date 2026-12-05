#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorRect {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(1)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(1)
    }
}

/// Maps normalized tablet coordinates (0..=65535) onto a monitor's virtual-desktop coordinates.
///
/// `InjectSyntheticPointerInput` (`POINTER_INFO::ptPixelLocation`) takes raw virtual-desktop
/// coordinates, the same space as `monitor.left/top` — which are negative for monitors placed
/// Left of / Above the primary. No `SM_XVIRTUALSCREEN` offset must be applied.
pub fn map_normalized_to_desktop(norm_x: u16, norm_y: u16, monitor: MonitorRect) -> (i32, i32) {
    let x = monitor.left + ((norm_x as f64 / 65535.0) * (monitor.width() - 1) as f64).round() as i32;
    let y = monitor.top + ((norm_y as f64 / 65535.0) * (monitor.height() - 1) as f64).round() as i32;
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_negative_left_and_top_monitors_to_raw_desktop_coords() {
        // Left secondary monitor spanning [-1920, -200 .. 0, 880].
        let left_mon = MonitorRect {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 880,
        };
        assert_eq!(map_normalized_to_desktop(0, 0, left_mon), (-1920, -200));
        assert_eq!(map_normalized_to_desktop(65535, 65535, left_mon), (-1, 879));

        // Primary monitor at the origin is unaffected by other monitors' placement.
        let primary = MonitorRect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        assert_eq!(map_normalized_to_desktop(0, 0, primary), (0, 0));
        assert_eq!(map_normalized_to_desktop(65535, 65535, primary), (2559, 1439));

        // Monitor placed Above the primary.
        let above = MonitorRect {
            left: 0,
            top: -1200,
            right: 1920,
            bottom: 0,
        };
        assert_eq!(map_normalized_to_desktop(32768, 0, above), (960, -1200));
    }
}
