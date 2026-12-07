use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    FindWindowW, GetCursorPos, GetSystemMetrics, LoadIconW, LoadImageW, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SetForegroundWindow, ShowWindow, TrackPopupMenu,
    TranslateMessage, CW_USEDEFAULT, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PM_REMOVE, SM_CXSMICON, SM_CYSMICON, SW_RESTORE, SW_SHOW,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

/// Title of the main window; the tray finds it by this to show it while egui is hidden.
pub const MAIN_WINDOW_TITLE: &str = "Ultra Display";
/// Resource id of the app icon embedded by build.rs (`app.rc`).
pub const APP_ICON_RESOURCE_ID: u16 = 1;

const WM_TRAY_ICON: u32 = WM_APP + 1;
const ID_SHOW: usize = 1001;
const ID_MIRROR: usize = 1002;
const ID_EXTEND: usize = 1003;
const ID_DISCONNECT: usize = 1004;
const ID_QUIT: usize = 1005;

pub const MODE_NONE: u8 = 0;
pub const MODE_MIRROR: u8 = 1;
pub const MODE_EXTEND: u8 = 2;

static TRAY_STATE: OnceLock<Arc<TrayCommands>> = OnceLock::new();

pub struct TrayCommands {
    pub show_requested: AtomicBool,
    /// MODE_MIRROR / MODE_EXTEND when picked from the tray menu.
    pub mode_requested: AtomicU8,
    pub disconnect_requested: AtomicBool,
    pub quit_requested: AtomicBool,
    pub stop: Arc<AtomicBool>,
    /// Written by the UI each frame; the tray mirrors it.
    pub tooltip: RwLock<String>,
    pub extend_mode: AtomicBool,
    pub connected: AtomicBool,
    /// Show a one-time balloon ("still running in the tray").
    pub notice_requested: AtomicBool,
    pub ctx: OnceLock<egui::Context>,
}

impl TrayCommands {
    pub fn shared(stop: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            show_requested: AtomicBool::new(false),
            mode_requested: AtomicU8::new(MODE_NONE),
            disconnect_requested: AtomicBool::new(false),
            quit_requested: AtomicBool::new(false),
            stop,
            tooltip: RwLock::new("Ultra Display - Ready".into()),
            extend_mode: AtomicBool::new(false),
            connected: AtomicBool::new(false),
            notice_requested: AtomicBool::new(false),
            ctx: OnceLock::new(),
        })
    }

    fn wake_ui(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }
}

fn main_window() -> Option<HWND> {
    let title = to_wide(MAIN_WINDOW_TITLE);
    unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())).ok() }
}

/// Shows and focuses the main window even while egui is hidden (it does not run frames then).
fn show_main_window(st: &TrayCommands) {
    st.show_requested.store(true, Ordering::Relaxed);
    if let Some(hwnd) = main_window() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
    st.wake_ui();
}

fn load_app_icon(small: bool) -> HICON {
    unsafe {
        let Ok(module) = GetModuleHandleW(PCWSTR::null()) else {
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        };
        let (cx, cy) = if small {
            (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))
        } else {
            (0, 0)
        };
        // MAKEINTRESOURCE(id)
        let id = PCWSTR(APP_ICON_RESOURCE_ID as usize as *const u16);
        match LoadImageW(module, id, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
            Ok(h) if !h.is_invalid() => HICON(h.0),
            _ => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        }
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

            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: load_app_icon(true),
                ..Default::default()
            };
            let mut shown_tip = cmds.tooltip.read().map(|t| t.clone()).unwrap_or_default();
            write_wide(&mut nid.szTip, &shown_tip);
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg = MSG::default();
            let mut quit_at: Option<Instant> = None;
            loop {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let tip = cmds.tooltip.read().map(|t| t.clone()).unwrap_or_default();
                if tip != shown_tip {
                    shown_tip = tip;
                    nid.uFlags = NIF_TIP;
                    write_wide(&mut nid.szTip, &shown_tip);
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
                if cmds.notice_requested.swap(false, Ordering::Relaxed) {
                    nid.uFlags = NIF_INFO;
                    nid.dwInfoFlags = NIIF_USER;
                    write_wide(&mut nid.szInfoTitle, "Ultra Display is still running");
                    write_wide(
                        &mut nid.szInfo,
                        "Your tablet can still connect. Right-click the tray icon to exit.",
                    );
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
                if cmds.stop.load(Ordering::Relaxed) {
                    // Normally the UI closes and the process exits; if the window is hidden and
                    // never gets to run a frame, make sure "Exit" still exits.
                    let t = *quit_at.get_or_insert_with(Instant::now);
                    if !cmds.quit_requested.load(Ordering::Relaxed) || t.elapsed() > Duration::from_secs(5) {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            nid.uFlags = NIF_ICON;
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if cmds.quit_requested.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                std::process::exit(0);
            }
        })
        .ok();
}

unsafe extern "system" fn tray_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY_ICON => {
            let event = lparam.0 as u32;
            if event == WM_LBUTTONDBLCLK || event == WM_LBUTTONUP {
                if let Some(st) = TRAY_STATE.get() {
                    show_main_window(st);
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
                    ID_SHOW => show_main_window(st),
                    ID_MIRROR => st.mode_requested.store(MODE_MIRROR, Ordering::Relaxed),
                    ID_EXTEND => st.mode_requested.store(MODE_EXTEND, Ordering::Relaxed),
                    ID_DISCONNECT => st.disconnect_requested.store(true, Ordering::Relaxed),
                    ID_QUIT => {
                        st.quit_requested.store(true, Ordering::Relaxed);
                        st.stop.store(true, Ordering::Relaxed);
                        if let Some(w) = main_window() {
                            let _ = PostMessageW(w, WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
                st.wake_ui();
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
    let st = TRAY_STATE.get();
    let extend = st.map(|s| s.extend_mode.load(Ordering::Relaxed)).unwrap_or(false);
    let connected = st.map(|s| s.connected.load(Ordering::Relaxed)).unwrap_or(false);

    let s_show = to_wide("Open Ultra Display");
    let s_mirror = to_wide("Mirror my screen");
    let s_extend = to_wide("Use as a second screen (Extend)");
    let s_disc = to_wide("Disconnect tablet");
    let s_quit = to_wide("Exit");

    let _ = AppendMenuW(menu, MF_STRING, ID_SHOW, PCWSTR(s_show.as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        menu,
        MF_STRING | if extend { Default::default() } else { MF_CHECKED },
        ID_MIRROR,
        PCWSTR(s_mirror.as_ptr()),
    );
    let _ = AppendMenuW(
        menu,
        MF_STRING | if extend { MF_CHECKED } else { Default::default() },
        ID_EXTEND,
        PCWSTR(s_extend.as_ptr()),
    );
    let _ = AppendMenuW(
        menu,
        MF_STRING | if connected { Default::default() } else { MF_GRAYED },
        ID_DISCONNECT,
        PCWSTR(s_disc.as_ptr()),
    );
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, PCWSTR(s_quit.as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_BOTTOMALIGN | TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

fn write_wide<const N: usize>(dst: &mut [u16; N], text: &str) {
    let utf16: Vec<u16> = text.encode_utf16().take(N - 1).collect();
    dst.fill(0);
    dst[..utf16.len()].copy_from_slice(&utf16);
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
