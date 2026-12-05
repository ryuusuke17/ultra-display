use std::collections::BTreeMap;
use ultra_proto::packet::{pen_flags, PenInput, TouchContact};
use windows::Win32::UI::Input::Pointer::{
    POINTER_FLAG_CANCELED, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
    POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PEN_FLAG_BARREL, PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE, PEN_MASK_TILT_X,
    PEN_MASK_TILT_Y,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PenLifecycleState {
    Idle,
    Hovering,
    InContact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SynthesizedPenFrame {
    pub x: i32,
    pub y: i32,
    pub pointer_flags: u32,
    pub pen_flags: u32,
    pub pen_mask: u32,
    pub pressure: u32,
    pub tilt_x: i32,
    pub tilt_y: i32,
}

/// Normalizes network pen packets into strictly valid Windows Pointer Device state transitions
/// so dropped `DOWN` or `UP` packets over Wi-Fi never leave Windows Ink stuck or rejected.
pub struct PenStateMachine {
    state: PenLifecycleState,
    last_x: i32,
    last_y: i32,
    last_pen_flags: u32,
}

impl Default for PenStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl PenStateMachine {
    pub fn new() -> Self {
        Self {
            state: PenLifecycleState::Idle,
            last_x: 0,
            last_y: 0,
            last_pen_flags: 0,
        }
    }

    pub fn state(&self) -> PenLifecycleState {
        self.state
    }

    pub fn process(&mut self, pen: &PenInput, vx: i32, vy: i32) -> Vec<SynthesizedPenFrame> {
        let mut out = Vec::with_capacity(2);
        let in_range = (pen.pen_flags & pen_flags::INRANGE) != 0;
        let in_contact = (pen.pen_flags & pen_flags::INCONTACT) != 0;
        let is_cancel = (pen.pen_flags & pen_flags::CANCEL) != 0;

        let mut win_pen_flags = 0u32;
        if (pen.pen_flags & pen_flags::BARREL1) != 0 || (pen.pen_flags & pen_flags::BARREL2) != 0 {
            win_pen_flags |= PEN_FLAG_BARREL;
        }
        if (pen.pen_flags & pen_flags::ERASER) != 0 {
            win_pen_flags |= PEN_FLAG_ERASER | PEN_FLAG_INVERTED;
        } else if (pen.pen_flags & pen_flags::INVERTED) != 0 {
            win_pen_flags |= PEN_FLAG_INVERTED;
        }

        let pressure = (pen.pressure as u32).min(1024);
        let tilt_x = (pen.tilt_x as i32).clamp(-90, 90);
        let tilt_y = (pen.tilt_y as i32).clamp(-90, 90);
        let pen_mask = PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y;

        if is_cancel {
            if self.state != PenLifecycleState::Idle {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_UP.0 | POINTER_FLAG_CANCELED.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure: 0,
                    tilt_x,
                    tilt_y,
                });
                self.state = PenLifecycleState::Idle;
            }
            self.last_x = vx;
            self.last_y = vy;
            self.last_pen_flags = win_pen_flags;
            return out;
        }

        match (self.state, in_range, in_contact) {
            // Contacting surface from Idle or Hovering -> legal DOWN
            (PenLifecycleState::Idle | PenLifecycleState::Hovering, _, true) => {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_INRANGE.0
                        | POINTER_FLAG_INCONTACT.0
                        | POINTER_FLAG_DOWN.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure,
                    tilt_x,
                    tilt_y,
                });
                self.state = PenLifecycleState::InContact;
            }
            // Continuing stroke -> UPDATE
            (PenLifecycleState::InContact, _, true) => {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_INRANGE.0
                        | POINTER_FLAG_INCONTACT.0
                        | POINTER_FLAG_UPDATE.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure,
                    tilt_x,
                    tilt_y,
                });
            }
            // Lifting tip while still hovering -> UP + INRANGE
            (PenLifecycleState::InContact, true, false) => {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UP.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure: 0,
                    tilt_x,
                    tilt_y,
                });
                self.state = PenLifecycleState::Hovering;
            }
            // Lifting tip and leaving hover range immediately -> UP (no INRANGE)
            (PenLifecycleState::InContact, false, false) => {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_UP.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure: 0,
                    tilt_x,
                    tilt_y,
                });
                self.state = PenLifecycleState::Idle;
            }
            // Hovering -> Hovering
            (PenLifecycleState::Idle | PenLifecycleState::Hovering, true, false) => {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UPDATE.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure: 0,
                    tilt_x,
                    tilt_y,
                });
                self.state = PenLifecycleState::Hovering;
            }
            // Hover exit -> UPDATE without INRANGE
            (PenLifecycleState::Hovering, false, false) => {
                out.push(SynthesizedPenFrame {
                    x: vx,
                    y: vy,
                    pointer_flags: POINTER_FLAG_UPDATE.0,
                    pen_flags: win_pen_flags,
                    pen_mask,
                    pressure: 0,
                    tilt_x,
                    tilt_y,
                });
                self.state = PenLifecycleState::Idle;
            }
            (PenLifecycleState::Idle, false, false) => {}
        }

        self.last_x = vx;
        self.last_y = vy;
        self.last_pen_flags = win_pen_flags;
        out
    }

    pub fn force_release(&mut self) -> Option<SynthesizedPenFrame> {
        let prev = self.state;
        self.state = PenLifecycleState::Idle;
        match prev {
            PenLifecycleState::Idle => None,
            PenLifecycleState::Hovering => Some(SynthesizedPenFrame {
                x: self.last_x,
                y: self.last_y,
                pointer_flags: POINTER_FLAG_UPDATE.0,
                pen_flags: self.last_pen_flags,
                pen_mask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
                pressure: 0,
                tilt_x: 0,
                tilt_y: 0,
            }),
            PenLifecycleState::InContact => Some(SynthesizedPenFrame {
                x: self.last_x,
                y: self.last_y,
                pointer_flags: POINTER_FLAG_UP.0 | POINTER_FLAG_CANCELED.0,
                pen_flags: self.last_pen_flags,
                pen_mask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
                pressure: 0,
                tilt_x: 0,
                tilt_y: 0,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SynthesizedTouchContact {
    pub contact_id: u32,
    pub x: i32,
    pub y: i32,
    pub pointer_flags: u32,
}

pub struct TouchStateMachine {
    active: BTreeMap<u16, (i32, i32)>,
}

impl Default for TouchStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl TouchStateMachine {
    pub fn new() -> Self {
        Self {
            active: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    pub fn process(
        &mut self,
        contacts: &[TouchContact],
        mut map_xy: impl FnMut(u16, u16) -> (i32, i32),
    ) -> Vec<SynthesizedTouchContact> {
        let mut frame = Vec::with_capacity(contacts.len().min(10));
        let mut seen_this_frame = BTreeMap::<u16, (i32, i32, u8)>::new();

        for c in contacts.iter().take(10) {
            let (vx, vy) = map_xy(c.norm_x, c.norm_y);
            seen_this_frame.insert(c.contact_id, (vx, vy, c.state));
        }

        // Emit all contacts present in the incoming frame.
        for (&id, &(vx, vy, state)) in &seen_this_frame {
            let was_active = self.active.contains_key(&id);
            match state {
                2 => {
                    // UP
                    if was_active {
                        self.active.remove(&id);
                        frame.push(SynthesizedTouchContact {
                            contact_id: id as u32,
                            x: vx,
                            y: vy,
                            pointer_flags: POINTER_FLAG_UP.0,
                        });
                    }
                }
                3 => {
                    // CANCEL
                    if was_active {
                        self.active.remove(&id);
                        frame.push(SynthesizedTouchContact {
                            contact_id: id as u32,
                            x: vx,
                            y: vy,
                            pointer_flags: POINTER_FLAG_UP.0 | POINTER_FLAG_CANCELED.0,
                        });
                    }
                }
                0 | 1 => {
                    // DOWN or MOVE: ensure legal DOWN if not previously active
                    if was_active {
                        self.active.insert(id, (vx, vy));
                        frame.push(SynthesizedTouchContact {
                            contact_id: id as u32,
                            x: vx,
                            y: vy,
                            pointer_flags: POINTER_FLAG_INRANGE.0
                                | POINTER_FLAG_INCONTACT.0
                                | POINTER_FLAG_UPDATE.0,
                        });
                    } else if self.active.len() < 10 {
                        self.active.insert(id, (vx, vy));
                        frame.push(SynthesizedTouchContact {
                            contact_id: id as u32,
                            x: vx,
                            y: vy,
                            pointer_flags: POINTER_FLAG_INRANGE.0
                                | POINTER_FLAG_INCONTACT.0
                                | POINTER_FLAG_DOWN.0,
                        });
                    }
                }
                _ => {}
            }
        }

        // Keep any remaining active pointers not listed in this delta packet updated.
        for (&id, &(ax, ay)) in &self.active {
            if !seen_this_frame.contains_key(&id) {
                frame.push(SynthesizedTouchContact {
                    contact_id: id as u32,
                    x: ax,
                    y: ay,
                    pointer_flags: POINTER_FLAG_INRANGE.0
                        | POINTER_FLAG_INCONTACT.0
                        | POINTER_FLAG_UPDATE.0,
                });
            }
        }

        frame
    }

    pub fn force_release_all(&mut self) -> Vec<SynthesizedTouchContact> {
        let released: Vec<_> = self
            .active
            .iter()
            .map(|(&id, &(x, y))| SynthesizedTouchContact {
                contact_id: id as u32,
                x,
                y,
                pointer_flags: POINTER_FLAG_UP.0 | POINTER_FLAG_CANCELED.0,
            })
            .collect();
        self.active.clear();
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_pen(flags: u16, pressure: u16, tilt_x: i8, tilt_y: i8) -> PenInput {
        PenInput {
            pen_flags: flags,
            norm_x: 32768,
            norm_y: 32768,
            pressure,
            tilt_x,
            tilt_y,
            client_event_us: 100,
        }
    }

    #[test]
    fn pen_hover_down_move_up_exit_lifecycle() {
        let mut sm = PenStateMachine::new();
        let f1 = sm.process(&mk_pen(pen_flags::INRANGE, 0, 10, -5), 100, 200);
        assert_eq!(f1.len(), 1);
        assert_eq!(
            f1[0].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UPDATE.0
        );
        assert_eq!(sm.state(), PenLifecycleState::Hovering);

        let f2 = sm.process(
            &mk_pen(
                pen_flags::INRANGE | pen_flags::INCONTACT | pen_flags::DOWN,
                512,
                15,
                -10,
            ),
            105,
            205,
        );
        assert_eq!(
            f2[0].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_DOWN.0
        );
        assert_eq!(f2[0].pressure, 512);
        assert_eq!(sm.state(), PenLifecycleState::InContact);

        let f3 = sm.process(
            &mk_pen(
                pen_flags::INRANGE | pen_flags::INCONTACT | pen_flags::ERASER | pen_flags::BARREL1,
                900,
                -120,
                120,
            ),
            120,
            220,
        );
        assert_eq!(
            f3[0].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_UPDATE.0
        );
        assert_eq!(
            f3[0].pen_flags,
            PEN_FLAG_BARREL | PEN_FLAG_ERASER | PEN_FLAG_INVERTED
        );
        assert_eq!(f3[0].tilt_x, -90);
        assert_eq!(f3[0].tilt_y, 90);

        let f4 = sm.process(&mk_pen(pen_flags::INRANGE | pen_flags::UP, 0, 0, 0), 120, 220);
        assert_eq!(
            f4[0].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UP.0
        );
        assert_eq!(sm.state(), PenLifecycleState::Hovering);

        let f5 = sm.process(&mk_pen(0, 0, 0, 0), 120, 220);
        assert_eq!(f5[0].pointer_flags, POINTER_FLAG_UPDATE.0);
        assert_eq!(sm.state(), PenLifecycleState::Idle);
    }

    #[test]
    fn pen_recovers_from_dropped_down_or_up_packets() {
        let mut sm = PenStateMachine::new();
        // Dropped DOWN packet -> arriving MOVE while Idle upgrades cleanly to DOWN
        let f = sm.process(
            &mk_pen(pen_flags::INRANGE | pen_flags::INCONTACT, 400, 0, 0),
            50,
            60,
        );
        assert_eq!(
            f[0].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_DOWN.0
        );

        // Force release cleanly cancels held contact
        let rel = sm.force_release().unwrap();
        assert_eq!(
            rel.pointer_flags,
            POINTER_FLAG_UP.0 | POINTER_FLAG_CANCELED.0
        );
        assert_eq!(sm.state(), PenLifecycleState::Idle);
    }

    #[test]
    fn touch_pinch_lifecycle_keeps_all_active_contacts() {
        let mut tm = TouchStateMachine::new();
        let f1 = tm.process(
            &[
                TouchContact {
                    contact_id: 1,
                    state: 0,
                    norm_x: 1000,
                    norm_y: 1000,
                },
                TouchContact {
                    contact_id: 2,
                    state: 0,
                    norm_x: 2000,
                    norm_y: 2000,
                },
            ],
            |x, y| (x as i32, y as i32),
        );
        assert_eq!(f1.len(), 2);
        assert_eq!(
            f1[0].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_DOWN.0
        );

        // Lift finger 1 while finger 2 stays updated (even if omitted from delta)
        let f2 = tm.process(
            &[TouchContact {
                contact_id: 1,
                state: 2,
                norm_x: 1050,
                norm_y: 1050,
            }],
            |x, y| (x as i32, y as i32),
        );
        assert_eq!(f2.len(), 2);
        assert_eq!(f2[0].contact_id, 1);
        assert_eq!(f2[0].pointer_flags, POINTER_FLAG_UP.0);
        assert_eq!(f2[1].contact_id, 2);
        assert_eq!(
            f2[1].pointer_flags,
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_UPDATE.0
        );
    }
}
