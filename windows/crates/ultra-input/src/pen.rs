use crate::state_machine::SynthesizedPenFrame;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_INFO, POINTER_PEN_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::PT_PEN;

pub struct SyntheticPenDevice {
    handle: HSYNTHETICPOINTERDEVICE,
}

unsafe impl Send for SyntheticPenDevice {}

impl SyntheticPenDevice {
    pub fn new() -> anyhow::Result<Self> {
        unsafe {
            let handle = CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT)?;
            Ok(Self { handle })
        }
    }

    pub fn inject(&self, frame: &SynthesizedPenFrame) -> Result<(), u32> {
        let info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 {
                penInfo: POINTER_PEN_INFO {
                    pointerInfo: POINTER_INFO {
                        pointerType: PT_PEN,
                        pointerId: 0,
                        frameId: 0,
                        pointerFlags: POINTER_FLAGS(frame.pointer_flags),
                        sourceDevice: Default::default(),
                        hwndTarget: Default::default(),
                        ptPixelLocation: POINT {
                            x: frame.x,
                            y: frame.y,
                        },
                        ptHimetricLocation: POINT::default(),
                        ptPixelLocationRaw: POINT {
                            x: frame.x,
                            y: frame.y,
                        },
                        ptHimetricLocationRaw: POINT::default(),
                        dwTime: 0,
                        historyCount: 1,
                        InputData: 0,
                        dwKeyStates: 0,
                        PerformanceCount: 0,
                        ButtonChangeType: Default::default(),
                    },
                    penFlags: frame.pen_flags,
                    penMask: frame.pen_mask,
                    pressure: frame.pressure,
                    rotation: 0,
                    tiltX: frame.tilt_x,
                    tiltY: frame.tilt_y,
                },
            },
        };

        unsafe {
            InjectSyntheticPointerInput(self.handle, &[info]).map_err(|e| e.code().0 as u32)
        }
    }
}

impl Drop for SyntheticPenDevice {
    fn drop(&mut self) {
        unsafe {
            DestroySyntheticPointerDevice(self.handle);
        }
    }
}
