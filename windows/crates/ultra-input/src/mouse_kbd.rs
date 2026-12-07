use ultra_proto::packet::{key_mods, mouse_buttons, RelativeInput};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEINPUT, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT,
};

pub fn inject_relative_input(rel: &RelativeInput) {
    match rel.kind {
        RelativeInput::KIND_MOUSE => inject_mouse(rel),
        RelativeInput::KIND_KEY_CHORD => inject_key_chord(rel.buttons_or_mods, rel.dx_or_vk as u16),
        RelativeInput::KIND_TEXT => inject_text_unit(rel.dx_or_vk as u16),
        _ => {}
    }
}

fn inject_mouse(rel: &RelativeInput) {
    let mut inputs = Vec::<INPUT>::with_capacity(4);
    let btns = rel.buttons_or_mods;

    let mut move_flags = MOUSEEVENTF_MOVE;
    if (btns & mouse_buttons::LEFT_DOWN) != 0 {
        move_flags |= MOUSEEVENTF_LEFTDOWN;
    }
    if (btns & mouse_buttons::LEFT_UP) != 0 {
        move_flags |= MOUSEEVENTF_LEFTUP;
    }
    if (btns & mouse_buttons::RIGHT_DOWN) != 0 {
        move_flags |= MOUSEEVENTF_RIGHTDOWN;
    }
    if (btns & mouse_buttons::RIGHT_UP) != 0 {
        move_flags |= MOUSEEVENTF_RIGHTUP;
    }
    if (btns & mouse_buttons::MIDDLE_DOWN) != 0 {
        move_flags |= MOUSEEVENTF_MIDDLEDOWN;
    }
    if (btns & mouse_buttons::MIDDLE_UP) != 0 {
        move_flags |= MOUSEEVENTF_MIDDLEUP;
    }

    if rel.dx_or_vk != 0 || rel.dy != 0 || btns != 0 {
        inputs.push(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: rel.dx_or_vk as i32,
                    dy: rel.dy as i32,
                    mouseData: 0,
                    dwFlags: move_flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }

    if rel.wheel_y != 0 {
        inputs.push(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: rel.wheel_y as i32 as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }

    if rel.wheel_x != 0 {
        inputs.push(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: rel.wheel_x as i32 as u32,
                    dwFlags: MOUSEEVENTF_HWHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }

    if !inputs.is_empty() {
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

fn inject_key_chord(mods: u8, vk: u16) {
    let mut mod_vks = Vec::<VIRTUAL_KEY>::with_capacity(4);
    if (mods & key_mods::CTRL) != 0 {
        mod_vks.push(VK_CONTROL);
    }
    if (mods & key_mods::SHIFT) != 0 {
        mod_vks.push(VK_SHIFT);
    }
    if (mods & key_mods::ALT) != 0 {
        mod_vks.push(VK_MENU);
    }
    if (mods & key_mods::WIN) != 0 {
        mod_vks.push(VK_LWIN);
    }

    let mut inputs = Vec::<INPUT>::with_capacity(mod_vks.len() * 2 + 2);
    let key_input = |w_vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: w_vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    for &m in &mod_vks {
        inputs.push(key_input(m, KEYBD_EVENT_FLAGS(0)));
    }
    if vk != 0 {
        inputs.push(key_input(VIRTUAL_KEY(vk), KEYBD_EVENT_FLAGS(0)));
        inputs.push(key_input(VIRTUAL_KEY(vk), KEYEVENTF_KEYUP));
    }
    for &m in mod_vks.iter().rev() {
        inputs.push(key_input(m, KEYEVENTF_KEYUP));
    }

    if !inputs.is_empty() {
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

/// Types one UTF-16 code unit with KEYEVENTF_UNICODE, so any character reaches the focused
/// window whatever the PC's keyboard layout. Surrogate pairs arrive as two calls in order.
fn inject_text_unit(unit: u16) {
    if unit == 0 {
        return;
    }
    let input = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [input(KEYEVENTF_UNICODE), input(KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}
