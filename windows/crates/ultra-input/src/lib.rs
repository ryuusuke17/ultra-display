pub mod coord_map;
pub mod mouse_kbd;
pub mod pen;
pub mod state_machine;
pub mod touch;

use coord_map::{map_normalized_to_desktop, MonitorRect};
use mouse_kbd::inject_relative_input;
use pen::SyntheticPenDevice;
use state_machine::{PenStateMachine, TouchStateMachine};
use std::time::{Duration, Instant};
use touch::SyntheticTouchDevice;
use tracing::{debug, warn};
use ultra_proto::packet::{PenInput, RelativeInput, TouchInput};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

pub fn enable_per_monitor_dpi_v2() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InputResult {
    pub injected: u64,
    pub uipi_blocked: bool,
}

/// Native Win32 Windows Ink (`PT_PEN`), Multi-Touch (`PT_TOUCH`), and Trackpad/Shortcut injector.
pub struct InputInjector {
    target_monitor: MonitorRect,
    pen_device: Option<SyntheticPenDevice>,
    touch_device: Option<SyntheticTouchDevice>,
    pen_sm: PenStateMachine,
    touch_sm: TouchStateMachine,
    pen_init_failed: bool,
    touch_init_failed: bool,
    last_pen_time: Option<Instant>,
    last_touch_time: Option<Instant>,
}

impl InputInjector {
    pub fn new(target_monitor: MonitorRect) -> Self {
        Self {
            target_monitor,
            pen_device: None,
            touch_device: None,
            pen_sm: PenStateMachine::new(),
            touch_sm: TouchStateMachine::new(),
            pen_init_failed: false,
            touch_init_failed: false,
            last_pen_time: None,
            last_touch_time: None,
        }
    }

    pub fn set_target_monitor(&mut self, target_monitor: MonitorRect) {
        self.target_monitor = target_monitor;
    }

    /// Windows refused the synthetic touch device (finger input can't be injected).
    pub fn touch_unavailable(&self) -> bool {
        self.touch_init_failed
    }

    /// Windows refused the synthetic pen device.
    pub fn pen_unavailable(&self) -> bool {
        self.pen_init_failed
    }

    pub fn target_monitor(&self) -> MonitorRect {
        self.target_monitor
    }


    fn ensure_pen_device(&mut self) -> Option<&SyntheticPenDevice> {
        if self.pen_device.is_none() && !self.pen_init_failed {
            match SyntheticPenDevice::new() {
                Ok(dev) => self.pen_device = Some(dev),
                Err(e) => {
                    warn!(err = %e, "CreateSyntheticPointerDevice(PT_PEN) failed");
                    self.pen_init_failed = true;
                }
            }
        }
        self.pen_device.as_ref()
    }

    fn ensure_touch_device(&mut self) -> Option<&SyntheticTouchDevice> {
        if self.touch_device.is_none() && !self.touch_init_failed {
            match SyntheticTouchDevice::new() {
                Ok(dev) => self.touch_device = Some(dev),
                Err(e) => {
                    warn!(err = %e, "CreateSyntheticPointerDevice(PT_TOUCH) failed");
                    self.touch_init_failed = true;
                }
            }
        }
        self.touch_device.as_ref()
    }

    pub fn handle_pen(&mut self, pen: &PenInput) -> InputResult {
        let (vx, vy) = map_normalized_to_desktop(pen.norm_x, pen.norm_y, self.target_monitor);
        let frames = self.pen_sm.process(pen, vx, vy);
        self.last_pen_time = Some(Instant::now());
        if frames.is_empty() {
            return InputResult::default();
        }
        let Some(dev) = self.ensure_pen_device() else {
            return InputResult::default();
        };
        let mut res = InputResult::default();
        for f in &frames {
            match dev.inject(f) {
                Ok(()) => res.injected += 1,
                Err(code) => {
                    // HRESULT E_ACCESSDENIED (0x80070005) or Win32 ERROR_ACCESS_DENIED (5)
                    if code == 5 || code == 0x8007_0005 {
                        res.uipi_blocked = true;
                    }
                }
            }
        }
        res
    }

    pub fn handle_touch(&mut self, touch: &TouchInput) -> InputResult {
        let target = self.target_monitor;
        let contacts = self
            .touch_sm
            .process(&touch.contacts, |nx, ny| map_normalized_to_desktop(nx, ny, target));
        self.last_touch_time = Some(Instant::now());
        if contacts.is_empty() {
            return InputResult::default();
        }
        let Some(dev) = self.ensure_touch_device() else {
            return InputResult::default();
        };
        let first = contacts[0];
        match dev.inject_frame(&contacts) {
            Ok(()) => {
                debug!(
                    n = contacts.len(),
                    x = first.x,
                    y = first.y,
                    flags = format_args!("{:#x}", first.pointer_flags),
                    "touch injected"
                );
                InputResult {
                    injected: 1,
                    uipi_blocked: false,
                }
            }
            Err(code) => {
                // Per-frame, so debug only; the host UI shows blocked touches as a count.
                debug!(
                    code = format_args!("{code:#x}"),
                    x = first.x,
                    y = first.y,
                    flags = format_args!("{:#x}", first.pointer_flags),
                    "touch injection failed"
                );
                InputResult {
                    injected: 0,
                    uipi_blocked: code == 5 || code == 0x8007_0005,
                }
            }
        }
    }

    pub fn handle_relative(&mut self, rel: &RelativeInput) {
        inject_relative_input(rel);
    }

    pub fn release_all(&mut self) {
        if let Some(frame) = self.pen_sm.force_release() {
            if let Some(dev) = &self.pen_device {
                let _ = dev.inject(&frame);
            }
        }
        if !self.touch_sm.is_empty() {
            let released = self.touch_sm.force_release_all();
            if let Some(dev) = &self.touch_device {
                let _ = dev.inject_frame(&released);
            }
        }
        self.last_pen_time = None;
        self.last_touch_time = None;
    }

    pub fn release_if_stale(&mut self, max_age: Duration) {
        if let Some(t) = self.last_pen_time {
            if t.elapsed() >= max_age {
                if let Some(frame) = self.pen_sm.force_release() {
                    if let Some(dev) = &self.pen_device {
                        let _ = dev.inject(&frame);
                    }
                }
                self.last_pen_time = None;
            }
        }
        if let Some(t) = self.last_touch_time {
            if t.elapsed() >= max_age && !self.touch_sm.is_empty() {
                let released = self.touch_sm.force_release_all();
                if let Some(dev) = &self.touch_device {
                    let _ = dev.inject_frame(&released);
                }
                self.last_touch_time = None;
            }
        }
    }
}
