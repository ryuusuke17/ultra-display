use crate::state_machine::SynthesizedTouchContact;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_INFO, POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PT_TOUCH, TOUCH_MASK_CONTACTAREA, TOUCH_MASK_PRESSURE,
};

pub struct SyntheticTouchDevice {
    handle: HSYNTHETICPOINTERDEVICE,
}

unsafe impl Send for SyntheticTouchDevice {}

impl SyntheticTouchDevice {
    pub fn new() -> anyhow::Result<Self> {
        unsafe {
            let handle = CreateSyntheticPointerDevice(PT_TOUCH, 10, POINTER_FEEDBACK_DEFAULT)?;
            Ok(Self { handle })
        }
    }

    pub fn inject_frame(&self, contacts: &[SynthesizedTouchContact]) -> Result<(), u32> {
        if contacts.is_empty() {
            return Ok(());
        }
        let infos: Vec<POINTER_TYPE_INFO> = contacts
            .iter()
            .take(10)
            .map(|c| {
                let rc = RECT {
                    left: c.x - 2,
                    top: c.y - 2,
                    right: c.x + 2,
                    bottom: c.y + 2,
                };
                POINTER_TYPE_INFO {
                    r#type: PT_TOUCH,
                    Anonymous: POINTER_TYPE_INFO_0 {
                        touchInfo: POINTER_TOUCH_INFO {
                            pointerInfo: POINTER_INFO {
                                pointerType: PT_TOUCH,
                                pointerId: c.contact_id,
                                frameId: 0,
                                pointerFlags: POINTER_FLAGS(c.pointer_flags),
                                sourceDevice: Default::default(),
                                hwndTarget: Default::default(),
                                ptPixelLocation: POINT { x: c.x, y: c.y },
                                ptHimetricLocation: POINT::default(),
                                ptPixelLocationRaw: POINT { x: c.x, y: c.y },
                                ptHimetricLocationRaw: POINT::default(),
                                dwTime: 0,
                                historyCount: 1,
                                InputData: 0,
                                dwKeyStates: 0,
                                PerformanceCount: 0,
                                ButtonChangeType: Default::default(),
                            },
                            touchFlags: 0,
                            touchMask: TOUCH_MASK_CONTACTAREA | TOUCH_MASK_PRESSURE,
                            rcContact: rc,
                            rcContactRaw: rc,
                            orientation: 0,
                            pressure: 512,
                        },
                    },
                }
            })
            .collect();

        unsafe { InjectSyntheticPointerInput(self.handle, &infos).map_err(|e| e.code().0 as u32) }
    }
}

impl Drop for SyntheticTouchDevice {
    fn drop(&mut self) {
        unsafe {
            DestroySyntheticPointerDevice(self.handle);
        }
    }
}
