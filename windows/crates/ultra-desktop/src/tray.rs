use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, LoadIconW, PeekMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    TrackPopupMenu, TranslateMessage, CW_USEDEFAULT, HICON, IDI_APPLICATION, MF_SEPARATOR,
    MF_STRING, MSG, PM_REMOVE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const ID_SHOW: usize = 1001;
const ID_TOGGLE_MODE: usize = 1002;
const ID_DISCONNECT: usize = 1003;
const ID_QUIT: usize = 1004;

static TRAY_STATE: OnceLock<Arc<TrayCommands>> = OnceLock::new();

pub struct TrayCommands {
    pub show_requested: Arc<AtomicBool>,
    pub toggle_mode_requested: Arc<AtomicBool>,
    pub disconnect_requested: Arc<AtomicBool>,
    pub quit_requested: Arc<AtomicBool>,
    pub stop: Arc<AtomicBool>,
}

impl TrayCommands {
    pub fn shared(stop: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            show_requested: Arc::new(AtomicBool::new(false)),
            toggle_mode_requested: Arc::new(AtomicBool::new(false)),
            disconnect_requested: Arc::new(AtomicBool::new(false)),
            quit_requested: Arc::new(AtomicBool::new(false)),
            stop,
        })
    }
}

pub fn spawn_tray_icon(cmds: Arc<TrayCommands>) {
    let _ = TRAY_STATE.set(cmds.clone());
    std::thread::Builder::new()
        .name("ultra-tray".into())
        .spawn(move || unsafe {
            let class_name = to_wide("UltraDisplayTrayClass");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(tray_wnd_proc),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let title = to_wide("UltraDisplayTray");
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPED,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                None,
                None,
                None,
                None,
            ) else {
                return;
            };

            let icon = LoadIconW(None, IDI_APPLICATION).unwrap_or(HICON::default());
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: icon,
                ..Default::default()
            };
            write_tip(&mut nid.szTip, "Ultra Display Host — Ready");
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg = MSG::default();
            while !cmds.stop.load(Ordering::Relaxed) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        })
        .ok();
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY_ICON => {
            let event = lparam.0 as u32;
            if event == WM_LBUTTONDBLCLK {
                if let Some(st) = TRAY_STATE.get() {
                    st.show_requested.store(true, Ordering::Relaxed);
                }
            } else if event == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd_id = wparam.0 & 0xffff;
            if let Some(st) = TRAY_STATE.get() {
                match cmd_id {
                    ID_SHOW => st.show_requested.store(true, Ordering::Relaxed),
                    ID_TOGGLE_MODE => st.toggle_mode_requested.store(true, Ordering::Relaxed),
                    ID_DISCONNECT => st.disconnect_requested.store(true, Ordering::Relaxed),
                    ID_QUIT => {
                        st.quit_requested.store(true, Ordering::Relaxed);
                        st.stop.store(true, Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let s_show = to_wide("Open Ultra Display");
    let s_mode = to_wide("Switch Mirror / Extend");
    let s_disc = to_wide("Disconnect Client");
    let s_quit = to_wide("Exit Ultra Display");

    let _ = AppendMenuW(menu, MF_STRING, ID_SHOW, PCWSTR(s_show.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, ID_TOGGLE_MODE, PCWSTR(s_mode.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, ID_DISCONNECT, PCWSTR(s_disc.as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, PCWSTR(s_quit.as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(
        menu,
        TPM_BOTTOMALIGN | TPM_LEFTALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
}

fn write_tip(dst: &mut [u16; 128], text: &str) {
    let utf16: Vec<u16> = text.encode_utf16().take(127).collect();
    dst.fill(0);
    dst[..utf16.len()].copy_from_slice(&utf16);
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
