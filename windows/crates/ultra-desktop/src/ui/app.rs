use super::theme::{self, palette};
use super::widgets::{
    banner, card, card_title, chip, metric, muted, page_title, primary_button, row, secondary_button,
    segmented, status_pill, Tone,
};
use crate::prefs::{Prefs, ThemeChoice};
use crate::selftest::{self, SelfTestOptions, SelfTestReport};
use crate::session::{DisplayModeChoice, EngineHandle, HostSettings};
use crate::tray::{TrayCommands, MODE_EXTEND, MODE_NONE};
use eframe::egui::{
    self, Align, Color32, Layout, Margin, RichText, Rounding, Sense, Stroke, TextureHandle, Ui, Vec2,
};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ultra_net::discovery::{host_arch, host_name, local_interface_summary};
use ultra_net::usb_tether::{AdapterKind, LocalNetInterface};
use ultra_vdd::{find_bundled_vdd_script, launch_elevated_vdd_install, ExtendPosition, VddInstallOutcome, VddStatus};

const LOGO_PNG: &[u8] = include_bytes!("../../assets/glyph-64.png");
const ICON_PNG: &[u8] = include_bytes!("../../assets/icon-256.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Display,
    Quality,
    Diagnostics,
    About,
}

enum InstallState {
    Idle,
    Running(Receiver<VddInstallOutcome>),
    Done(VddInstallOutcome),
    Error(String),
}

enum SelfTestState {
    Idle,
    Running(Receiver<SelfTestReport>),
    Done(SelfTestReport, Option<std::path::PathBuf>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Preset {
    Battery,
    Balanced,
    Smooth,
    Custom,
}

impl Preset {
    fn values(self) -> Option<(u32, u32)> {
        match self {
            Self::Battery => Some((60, 15_000)),
            Self::Balanced => Some((90, 30_000)),
            Self::Smooth => Some((120, 40_000)),
            Self::Custom => None,
        }
    }
    fn detect(fps: u32, kbps: u32) -> Self {
        [Self::Battery, Self::Balanced, Self::Smooth]
            .into_iter()
            .find(|p| p.values() == Some((fps, kbps)))
            .unwrap_or(Self::Custom)
    }
}

/// What the dashboard shows at the top.
enum Status {
    Connected { device: String, usb: bool, extend: bool },
    UsbDetected,
    Waiting,
}

pub struct UltraApp {
    engine: EngineHandle,
    tray: Arc<TrayCommands>,
    prefs: Prefs,
    page: Page,
    interfaces: Vec<LocalNetInterface>,
    last_iface_refresh: Instant,
    copied: Option<(String, Instant)>,
    install: InstallState,
    selftest: SelfTestState,
    logo: Option<TextureHandle>,
    icon: Option<TextureHandle>,
    quitting: bool,
    saved_note_until: Option<Instant>,
    advanced_open: bool,
}

fn load_texture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<TextureHandle> {
    let data = eframe::icon_data::from_png_bytes(png).ok()?;
    let img = egui::ColorImage::from_rgba_unmultiplied([data.width as usize, data.height as usize], &data.rgba);
    Some(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
}

fn theme_pref(t: ThemeChoice) -> egui::ThemePreference {
    match t {
        ThemeChoice::System => egui::ThemePreference::System,
        ThemeChoice::Light => egui::ThemePreference::Light,
        ThemeChoice::Dark => egui::ThemePreference::Dark,
    }
}

fn link_label(kind: AdapterKind) -> (&'static str, &'static str) {
    match kind {
        AdapterKind::UsbTether => ("USB tethering", "Phone/tablet shares its connection over USB"),
        AdapterKind::HotspotOrWifi => ("Wi-Fi / Hotspot", "Both devices on the same Wi-Fi or hotspot"),
        AdapterKind::EthernetLan => ("Wired network", "PC on Ethernet, tablet on the same network"),
    }
}

impl UltraApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: EngineHandle, tray: Arc<TrayCommands>, prefs: Prefs) -> Self {
        theme::install(&cc.egui_ctx);
        cc.egui_ctx.set_theme(theme_pref(prefs.theme));
        let _ = tray.ctx.set(cc.egui_ctx.clone());
        Self {
            logo: load_texture(&cc.egui_ctx, "logo", LOGO_PNG),
            icon: load_texture(&cc.egui_ctx, "icon", ICON_PNG),
            engine,
            tray,
            prefs,
            page: start_page(),
            interfaces: local_interface_summary(),
            last_iface_refresh: Instant::now(),
            copied: None,
            install: InstallState::Idle,
            selftest: SelfTestState::Idle,
            quitting: false,
            saved_note_until: None,
            advanced_open: false,
        }
    }

    fn settings(&self) -> HostSettings {
        self.engine.settings.read().map(|g| g.clone()).unwrap_or_default()
    }

    /// Stores changed settings, applies them to the running session and saves them.
    fn commit_settings(&mut self, cfg: HostSettings) {
        if let Ok(mut g) = self.engine.settings.write() {
            *g = cfg.clone();
        }
        self.engine.config_dirty.store(true, Ordering::Relaxed);
        self.prefs.capture_from(&cfg);
        self.prefs.save();
        self.saved_note_until = Some(Instant::now() + Duration::from_secs(3));
    }

    fn status(&self) -> Status {
        let s = &self.engine.stats;
        if s.connected.load(Ordering::Relaxed) {
            Status::Connected {
                device: self.engine.connected_device_name.read().map(|g| g.clone()).unwrap_or_default(),
                usb: s.is_adb_usb.load(Ordering::Relaxed),
                extend: s.extend_mode_active.load(Ordering::Relaxed),
            }
        } else if self.engine.adb_present.load(Ordering::Relaxed) || s.usb_tether_present.load(Ordering::Relaxed) {
            Status::UsbDetected
        } else {
            Status::Waiting
        }
    }

    fn vdd(&self) -> VddStatus {
        self.engine.vdd_status.read().map(|g| g.clone()).unwrap_or_default()
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        if self.tray.quit_requested.load(Ordering::Relaxed) && !self.quitting {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.tray.show_requested.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.tray.disconnect_requested.swap(false, Ordering::Relaxed) {
            self.engine.disconnect_requested.store(true, Ordering::Relaxed);
        }

        // Close button hides to the tray; Exit from the tray really quits.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            if !self.prefs.tray_notice_shown {
                self.prefs.tray_notice_shown = true;
                self.prefs.save();
                self.tray.notice_requested.store(true, Ordering::Relaxed);
            }
        }
    }

    fn sync_tray(&self, status: &Status) {
        let tip = match status {
            Status::Connected { device, extend, .. } => format!(
                "Ultra Display - {} ({})",
                device,
                if *extend { "second screen" } else { "mirroring" }
            ),
            Status::UsbDetected => "Ultra Display - USB device found".into(),
            Status::Waiting => "Ultra Display - Ready to connect".into(),
        };
        if let Ok(mut t) = self.tray.tooltip.write() {
            if *t != tip {
                *t = tip;
            }
        }
        self.tray
            .extend_mode
            .store(self.settings().display_mode == DisplayModeChoice::Extend, Ordering::Relaxed);
        self.tray
            .connected
            .store(matches!(status, Status::Connected { .. }), Ordering::Relaxed);
    }

    fn copy_button(&mut self, ui: &mut Ui, value: String) {
        let copied = self
            .copied
            .as_ref()
            .map(|(v, t)| *v == value && t.elapsed() < Duration::from_secs(2))
            .unwrap_or(false);
        if secondary_button(ui, if copied { "Copied" } else { "Copy" }).clicked() {
            ui.ctx().copy_text(value.clone());
            self.copied = Some((value, Instant::now()));
        }
    }

    // ---------------------------------------------------------------- chrome

    fn top_bar(&mut self, ctx: &egui::Context, status: &Status) {
        let p = palette(ctx);
        egui::TopBottomPanel::top("top")
            .exact_height(60.0)
            .frame(egui::Frame::none().fill(p.sidebar).inner_margin(Margin::symmetric(18.0, 10.0)).stroke(Stroke::new(1.0_f32, p.border)))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(logo) = &self.logo {
                        let h = 26.0;
                        let w = h * logo.size()[0] as f32 / logo.size()[1] as f32;
                        ui.image((logo.id(), Vec2::new(w, h)));
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Ultra Display").size(18.0).strong().color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match status {
                        Status::Connected { device, usb, .. } => {
                            if secondary_button(ui, "Disconnect").clicked() {
                                self.engine.disconnect_requested.store(true, Ordering::Relaxed);
                            }
                            status_pill(
                                ui,
                                p.ok,
                                &format!("Connected to {} ({})", device, if *usb { "USB" } else { "Wi-Fi" }),
                            );
                        }
                        Status::UsbDetected => status_pill(ui, theme::CYAN, "Tablet found on USB"),
                        Status::Waiting => status_pill(ui, p.muted, "Ready to connect"),
                    });
                });
                let full = ui.max_rect().expand2(Vec2::new(18.0, 10.0));
                let line = egui::Rect::from_min_max(egui::pos2(full.left(), full.bottom() - 2.0), full.right_bottom());
                theme::brand_gradient(&ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("brand"))), line);
            });
    }

    fn side_nav(&mut self, ctx: &egui::Context) {
        let p = palette(ctx);
        egui::SidePanel::left("nav")
            .exact_width(196.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(p.sidebar).inner_margin(Margin::symmetric(12.0, 16.0)).stroke(Stroke::new(1.0_f32, p.border)))
            .show(ctx, |ui| {
                for (page, label, hint) in [
                    (Page::Home, "Home", "Connect your tablet"),
                    (Page::Display, "Display", "Mirror or second screen"),
                    (Page::Quality, "Quality", "Smoothness & sharpness"),
                    (Page::Diagnostics, "Diagnostics", "Stats & self-test"),
                    (Page::About, "About", "Version & appearance"),
                ] {
                    let selected = self.page == page;
                    let resp = egui::Frame::none()
                        .fill(if selected { p.card } else { Color32::TRANSPARENT })
                        .stroke(if selected { Stroke::new(1.0_f32, p.border) } else { Stroke::NONE })
                        .rounding(Rounding::same(10.0))
                        .inner_margin(Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::new(3.0, 30.0), Sense::hover());
                                if selected {
                                    ui.painter().rect_filled(r, Rounding::same(2.0), p.accent);
                                }
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.label(RichText::new(label).strong().color(p.text));
                                    ui.label(RichText::new(hint).small().color(p.muted));
                                });
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() {
                        self.page = page;
                    }
                    if resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    ui.add_space(2.0);
                }
            });
    }

    // ---------------------------------------------------------------- pages

    fn page_home(&mut self, ui: &mut Ui, status: &Status) {
        let p = palette(ui.ctx());
        let port = self.engine.active_port.load(Ordering::Relaxed);
        let auth_err = self.engine.last_auth_error.read().map(|g| g.clone()).unwrap_or_default();

        match status {
            Status::Connected { device, usb, extend } => {
                page_title(ui, "You're connected", "Your tablet is showing this PC.");
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(device).size(20.0).strong().color(p.text));
                        chip(ui, if *usb { "USB cable" } else { "Wi-Fi" }, p.accent, p.info_bg);
                        chip(ui, if *extend { "Second screen" } else { "Mirroring" }, p.ok, p.ok_bg);
                    });
                    let fps = self.engine.stats.fps.load(Ordering::Relaxed);
                    let kbps = self.engine.stats.bitrate_kbps.load(Ordering::Relaxed);
                    let sw = self.engine.stats.stream_width.load(Ordering::Relaxed);
                    let sh = self.engine.stats.stream_height.load(Ordering::Relaxed);
                    let size = if sw > 0 { format!("{sw}×{sh}  ·  ") } else { String::new() };
                    muted(ui, format!("{size}{fps} frames per second  ·  {:.1} Mbps", kbps as f32 / 1000.0));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if secondary_button(ui, "Fix image glitches").on_hover_text("Sends a fresh full picture to the tablet").clicked() {
                            self.engine.force_idr.store(true, Ordering::Relaxed);
                        }
                        if secondary_button(ui, "Disconnect").clicked() {
                            self.engine.disconnect_requested.store(true, Ordering::Relaxed);
                        }
                    });
                });
            }
            _ => {
                page_title(ui, "Connect your tablet", "No codes, no pairing: pick this PC on your tablet.");
                card(ui, |ui| {
                    let steps = [
                        ("Open Ultra Display on your tablet or phone", "Install the Android app first if you haven't yet.".to_string()),
                        (
                            "Tap this PC in the list",
                            format!("It appears as \"{}\". Or plug in a USB cable with USB debugging on.", host_name()),
                        ),
                        ("Use it as a second screen", "Draw with your pen, touch, and drag windows across.".to_string()),
                    ];
                    for (i, (title, body)) in steps.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 15.0, p.accent);
                            ui.painter().text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("{}", i + 1),
                                egui::FontId::proportional(14.0),
                                p.on_accent,
                            );
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(*title).strong().color(p.text));
                                ui.label(RichText::new(body).color(p.muted));
                            });
                        });
                        if i < steps.len() - 1 {
                            ui.add_space(6.0);
                        }
                    }
                    if matches!(status, Status::UsbDetected) {
                        ui.add_space(8.0);
                        banner(ui, Tone::Info, "Tablet found on USB", "Open Ultra Display on it; it connects by itself.", None);
                    }
                });
            }
        }

        if !auth_err.is_empty() && !matches!(status, Status::Connected { .. }) {
            ui.add_space(10.0);
            let (title, body) = friendly_error(&auth_err);
            if banner(ui, Tone::Error, &title, &body, Some("Use Mirror instead")) {
                let mut cfg = self.settings();
                cfg.display_mode = DisplayModeChoice::Mirror;
                self.commit_settings(cfg);
                if let Ok(mut e) = self.engine.last_auth_error.write() {
                    e.clear();
                }
            }
        }

        let touch_failed = self.engine.stats.touch_device_failed.load(Ordering::Relaxed);
        let pen_failed = self.engine.stats.pen_device_failed.load(Ordering::Relaxed);
        if touch_failed || pen_failed {
            ui.add_space(10.0);
            let what = match (touch_failed, pen_failed) {
                (true, true) => "Touch and pen don't work on this PC",
                (true, false) => "Touch doesn't work on this PC",
                _ => "The pen doesn't work on this PC",
            };
            banner(
                ui,
                Tone::Warn,
                what,
                "Windows refused to add Ultra Display's touch input. Restart Ultra Display; if it keeps happening, use the tablet's Trackpad mode instead.",
                None,
            );
        }

        let uipi = self.engine.stats.uipi_blocked_count.load(Ordering::Relaxed);
        if uipi > 0 && !is_elevated() {
            ui.add_space(10.0);
            if banner(
                ui,
                Tone::Warn,
                "Pen and touch can't reach an administrator window",
                "Windows blocks input into apps running as administrator unless Ultra Display runs as administrator too.",
                Some("Restart as administrator"),
            ) && relaunch_elevated()
            {
                self.quit(ui.ctx());
            }
        }

        ui.add_space(10.0);
        card(ui, |ui| {
            card_title(ui, "Ways to connect", Some("Your tablet finds this PC automatically. If it doesn't, type one of these addresses in the app."));
            if self.interfaces.is_empty() {
                muted(ui, format!("No network connection found. A USB cable still works (port {port})."));
            }
            // Virtual adapters (WSL, Hyper-V, VMs) can't reach a tablet; don't offer them.
            let ifaces: Vec<LocalNetInterface> =
                self.interfaces.iter().filter(|i| !is_virtual_adapter(i)).cloned().collect();
            for iface in ifaces {
                let (label, hint) = link_label(iface.kind);
                let addr = format!("{}:{}", iface.ip, port);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(220.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new(label).strong().color(p.text));
                        ui.label(RichText::new(hint).small().color(p.muted));
                    });
                    ui.label(RichText::new(&addr).monospace().size(15.0).color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.copy_button(ui, addr.clone()));
                });
                ui.separator();
            }
            let adb = self.engine.adb_present.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(220.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("USB cable").strong().color(p.text));
                    ui.label(RichText::new("Lowest latency; needs USB debugging").small().color(p.muted));
                });
                if adb {
                    chip(ui, "Tablet detected", p.ok, p.ok_bg);
                } else {
                    muted(ui, "Not plugged in");
                }
            });
        });
    }

    fn page_display(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        page_title(ui, "Display", "Choose what your tablet shows.");
        let mut cfg = self.settings();
        let mut changed = false;
        let vdd = self.vdd();

        card(ui, |ui| {
            card_title(ui, "Mode", None);
            changed |= segmented(
                ui,
                &mut cfg.display_mode,
                &[(DisplayModeChoice::Mirror, "Mirror"), (DisplayModeChoice::Extend, "Second screen")],
            );
            ui.add_space(4.0);
            match cfg.display_mode {
                DisplayModeChoice::Mirror => {
                    muted(ui, "The tablet shows the same picture as one of your PC's screens.");
                    let mons = self.engine.monitors.read().map(|g| g.clone()).unwrap_or_default();
                    if mons.len() > 1 {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Which screen?").strong());
                        for m in &mons {
                            let label = format!(
                                "Screen {}  ·  {}x{}{}",
                                m.index + 1,
                                m.width,
                                m.height,
                                if m.primary { "  ·  main" } else { "" }
                            );
                            changed |= ui.radio_value(&mut cfg.selected_monitor, m.index, label).changed();
                        }
                    }
                }
                DisplayModeChoice::Extend => {
                    muted(ui, "The tablet becomes an extra screen next to your PC's. Drag windows onto it.");
                    ui.add_space(8.0);
                    ui.label(RichText::new("Where is the tablet?").strong());
                    changed |= position_picker(ui, &mut cfg.extend_position);
                    ui.add_space(4.0);
                    changed |= ui
                        .checkbox(&mut cfg.auto_unload_vdd, "Put my screens back the way they were when the tablet disconnects")
                        .changed();
                }
            }
        });

        ui.add_space(10.0);
        card(ui, |ui| {
            card_title(ui, "Second-screen support", Some("Extend needs a virtual display, or a monitor / dummy plug connected to the PC."));
            self.vdd_section(ui, &vdd);
            let extend_status = self.engine.extend_status.read().map(|g| g.clone()).unwrap_or_default();
            if !extend_status.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Last setup: {extend_status}")).small().color(p.muted));
            }
        });

        if changed {
            self.commit_settings(cfg);
        }
    }

    fn vdd_section(&mut self, ui: &mut Ui, vdd: &VddStatus) {
        // Poll a running install.
        if let InstallState::Running(rx) = &self.install {
            if let Ok(outcome) = rx.try_recv() {
                self.install = InstallState::Done(outcome);
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(300));
            }
        }
        let restart_needed = vdd.needs_restart()
            || matches!(self.install, InstallState::Done(VddInstallOutcome::RebootRequired));

        if vdd.installed {
            banner(
                ui,
                Tone::Ok,
                "Virtual display ready",
                &format!(
                    "Second screen works without extra hardware.{}",
                    if vdd.active_virtual_monitors > 0 { " The virtual screen is on now." } else { "" }
                ),
                None,
            );
        } else if restart_needed {
            banner(
                ui,
                Tone::Warn,
                "Restart your PC to finish",
                &match vdd.problem_code {
                    Some(code) => format!("The virtual display is installed but Windows hasn't started it yet (code {code})."),
                    None => "The virtual display is installed and starts after a restart.".into(),
                },
                None,
            );
        } else if !vdd.external_available.is_empty() {
            banner(
                ui,
                Tone::Ok,
                "Using your connected display",
                &format!(
                    "Second screen will use {} and set it to the tablet's resolution while connected.",
                    vdd.external_available.join(", ")
                ),
                None,
            );
        } else if vdd.blocked_by_policy {
            banner(
                ui,
                Tone::Warn,
                "This PC can't add a virtual screen",
                "Windows on ARM with Secure Boot only accepts display drivers signed by Microsoft. Plug in an HDMI or USB-C dummy plug (or a monitor) to use Second screen, or use Mirror.",
                None,
            );
        } else {
            match &self.install {
                InstallState::Running(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Installing... approve the Windows prompt if it appears.");
                    });
                }
                InstallState::Done(VddInstallOutcome::Failed(code)) => {
                    if banner(
                        ui,
                        Tone::Error,
                        "The install didn't finish",
                        &format!("The installer stopped with code {code}. Details: C:\\VirtualDisplayDriver\\install.log"),
                        Some("Try again"),
                    ) {
                        self.start_install();
                    }
                }
                InstallState::Error(e) => {
                    if banner(ui, Tone::Error, "Couldn't start the installer", e, Some("Try again")) {
                        self.start_install();
                    }
                }
                _ => {
                    if banner(
                        ui,
                        Tone::Info,
                        "Add a virtual screen",
                        "Installs a small, free display driver so your tablet can be a true second screen. Windows will ask for administrator permission.",
                        Some("Install"),
                    ) {
                        self.start_install();
                    }
                }
            }
        }
    }

    fn start_install(&mut self) {
        self.install = match find_bundled_vdd_script() {
            Some(script) => match launch_elevated_vdd_install(&script) {
                Ok(rx) => InstallState::Running(rx),
                Err(e) => InstallState::Error(format!("{e}")),
            },
            None => InstallState::Error(
                "The driver files aren't included with this copy. Reinstall Ultra Display, or run: winget install VirtualDrivers.Virtual-Display-Driver".into(),
            ),
        };
    }

    fn page_quality(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        page_title(ui, "Quality", "Balance smoothness, sharpness and battery.");
        let mut cfg = self.settings();
        let mut changed = false;
        let current = Preset::detect(cfg.target_fps, cfg.max_bitrate_kbps);

        card(ui, |ui| {
            card_title(ui, "Preset", None);
            let w = ((ui.available_width() - 16.0) / 3.0).max(120.0);
            ui.horizontal(|ui| {
                for (preset, title, body) in [
                    (Preset::Battery, "Battery saver", "60 Hz · 15 Mbps"),
                    (Preset::Balanced, "Balanced", "90 Hz · 30 Mbps"),
                    (Preset::Smooth, "Smooth", "120 Hz · 40 Mbps"),
                ] {
                    let selected = current == preset;
                    let resp = egui::Frame::none()
                        .fill(if selected { p.info_bg } else { p.card_alt })
                        .stroke(Stroke::new(if selected { 2.0_f32 } else { 1.0 }, if selected { p.accent } else { p.border }))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(Margin::same(12.0))
                        .show(ui, |ui| {
                            ui.set_width(w - 24.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(RichText::new(title).strong().color(p.text));
                                ui.label(RichText::new(body).small().color(p.muted));
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.clicked() && !selected {
                        if let Some((fps, kbps)) = preset.values() {
                            cfg.target_fps = fps;
                            cfg.max_bitrate_kbps = kbps;
                            changed = true;
                        }
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                }
            });
            if current == Preset::Custom {
                muted(ui, format!("Custom: {} Hz · {} Mbps", cfg.target_fps, cfg.max_bitrate_kbps / 1000));
            }
            muted(ui, "Wi-Fi works best with Balanced. Use Smooth over a USB cable.");
        });

        ui.add_space(10.0);
        card(ui, |ui| {
            let header = egui::CollapsingHeader::new(RichText::new("Advanced").strong().size(16.0))
                .open(Some(self.advanced_open))
                .show(ui, |ui| {
                    row(ui, "Frame rate", |ui| {
                        for f in [60u32, 90, 120] {
                            if ui.selectable_label(cfg.target_fps == f, format!("{f} Hz")).clicked() && cfg.target_fps != f {
                                cfg.target_fps = f;
                                changed = true;
                            }
                        }
                    });
                    row(ui, "Resolution", |ui| {
                        for (cap, label) in [(0u32, "Tablet's choice"), (2560, "2560"), (1920, "1920"), (1600, "1600"), (1280, "1280")] {
                            if ui.selectable_label(cfg.max_long_side == cap, label).clicked() && cfg.max_long_side != cap {
                                cfg.max_long_side = cap;
                                changed = true;
                            }
                        }
                    });
                    muted(ui, "Longest side in pixels. Lower is lighter on Wi-Fi; in Second screen mode it's the tablet monitor's size.");
                    row(ui, "Max bitrate", |ui| {
                        let mut mbps = (cfg.max_bitrate_kbps / 1000) as f32;
                        let r = ui.add(egui::Slider::new(&mut mbps, 5.0..=100.0).step_by(5.0).suffix(" Mbps"));
                        cfg.max_bitrate_kbps = (mbps as u32) * 1000;
                        // Apply when the drag ends, not on every pixel (each change restarts the stream).
                        if r.drag_stopped() || (r.changed() && !r.dragged()) {
                            changed = true;
                        }
                    });
                    row(ui, "Video format", |ui| {
                        changed |= segmented(ui, &mut cfg.prefer_hevc, &[(true, "HEVC (sharper)"), (false, "H.264 (most compatible)")]);
                    });
                    row(ui, "Mouse pointer", |ui| {
                        changed |= ui
                            .checkbox(&mut cfg.hardware_cursor, "Draw separately (smoother pointer)")
                            .changed();
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if secondary_button(ui, "Fix image glitches").clicked() {
                            self.engine.force_idr.store(true, Ordering::Relaxed);
                        }
                        muted(ui, "Sends a fresh full picture to the tablet.");
                    });
                    if secondary_button(ui, "Reset to defaults").clicked() {
                        let d = HostSettings::default();
                        cfg.target_fps = d.target_fps;
                        cfg.max_bitrate_kbps = d.max_bitrate_kbps;
                        cfg.prefer_hevc = d.prefer_hevc;
                        cfg.hardware_cursor = d.hardware_cursor;
                        cfg.max_long_side = d.max_long_side;
                        changed = true;
                    }
                });
            if header.header_response.clicked() {
                self.advanced_open = !self.advanced_open;
            }
        });

        if changed {
            self.commit_settings(cfg);
        }
    }

    fn page_diagnostics(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        page_title(ui, "Diagnostics", "Live numbers and a self-test for second-screen mode.");
        let s = self.engine.stats.clone();
        let connected = s.connected.load(Ordering::Relaxed);
        let enc = self.engine.encoder_name.read().map(|g| g.clone()).unwrap_or_default();

        card(ui, |ui| {
            card_title(ui, "Stream", if connected { None } else { Some("Numbers appear while a tablet is connected.") });
            let w = ((ui.available_width() - 3.0 * 8.0) / 4.0 - 28.0).max(70.0);
            let items = [
                ("Frame rate", format!("{} fps", s.fps.load(Ordering::Relaxed))),
                ("Bitrate", format!("{:.1} Mbps", s.bitrate_kbps.load(Ordering::Relaxed) as f32 / 1000.0)),
                ("Capture", format!("{:.1} ms", s.capture_us.load(Ordering::Relaxed) as f32 / 1000.0)),
                ("Encode", format!("{:.1} ms", s.encode_us.load(Ordering::Relaxed) as f32 / 1000.0)),
                ("Packet loss", format!("{:.1} %", s.loss_permille.load(Ordering::Relaxed) as f32 / 10.0)),
                ("Recovery data", format!("{} %", s.fec_parity_pct.load(Ordering::Relaxed))),
                ("Pen events", format!("{}", s.pen_events_injected.load(Ordering::Relaxed))),
                ("Touch events", format!("{}", s.touch_events_injected.load(Ordering::Relaxed))),
            ];
            egui::Grid::new("metrics").num_columns(4).spacing([8.0, 8.0]).show(ui, |ui| {
                for (i, (label, value)) in items.iter().enumerate() {
                    metric(ui, label, value, w);
                    if i % 4 == 3 {
                        ui.end_row();
                    }
                }
            });
            ui.add_space(4.0);
            muted(ui, format!("Encoder: {}", if enc.is_empty() { "Idle" } else { &enc }));
            egui::CollapsingHeader::new("Network details").show(ui, |ui| {
                let on = |b: bool| if b { "on" } else { "off" };
                muted(ui, format!("Wi-Fi low-latency mode: {}", on(s.wlan_media_mode.load(Ordering::Relaxed))));
                muted(ui, format!("Traffic priority (WMM QoS): {}", on(s.qos_active.load(Ordering::Relaxed))));
                muted(ui, format!("Gradual refresh: {}", on(s.intra_refresh_active.load(Ordering::Relaxed))));
                muted(ui, format!("Send pacing: {} µs", s.pacing_window_us.load(Ordering::Relaxed)));
                muted(ui, format!("Pointer updates sent: {}", s.cursor_packets_sent.load(Ordering::Relaxed)));
            });
            ui.add_space(4.0);
            if secondary_button(ui, "Copy diagnostics").clicked() {
                ui.ctx().copy_text(self.diagnostics_text());
                self.copied = Some(("diag".into(), Instant::now()));
            }
        });

        ui.add_space(10.0);
        card(ui, |ui| {
            card_title(
                ui,
                "Second-screen self-test",
                Some("Turns on the second screen for a few seconds, records and encodes it, then puts your screens back. Your screens may flicker."),
            );
            if let SelfTestState::Running(rx) = &self.selftest {
                if let Ok(report) = rx.try_recv() {
                    let path = selftest::save(&report).ok();
                    self.selftest = SelfTestState::Done(report, path);
                } else {
                    ui.ctx().request_repaint_after(Duration::from_millis(300));
                }
            }
            match &self.selftest {
                SelfTestState::Running(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Testing... this takes about 15 seconds.");
                    });
                }
                _ => {
                    ui.add_enabled_ui(!connected, |ui| {
                        if primary_button(ui, "Run self-test").clicked() {
                            let (tx, rx) = std::sync::mpsc::channel();
                            std::thread::spawn(move || {
                                let _ = tx.send(selftest::run(SelfTestOptions::default()));
                            });
                            self.selftest = SelfTestState::Running(rx);
                        }
                    });
                    if connected {
                        muted(ui, "Disconnect the tablet first.");
                    }
                }
            }
            if let SelfTestState::Done(report, path) = &self.selftest {
                ui.add_space(6.0);
                if report.passed {
                    banner(ui, Tone::Ok, "Self-test passed", "Second screen works on this PC.", None);
                } else {
                    banner(ui, Tone::Error, "Self-test found problems", "See the report below.", None);
                }
                let text = report.text.clone();
                let path = path.clone();
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(&text).monospace().size(12.0).color(p.text)).wrap());
                });
                ui.horizontal(|ui| {
                    if secondary_button(ui, "Copy report").clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                    if let Some(path) = &path {
                        muted(ui, format!("Saved to {}", path.display()));
                    }
                });
            }
        });
    }

    fn diagnostics_text(&self) -> String {
        let s = &self.engine.stats;
        let vdd = self.vdd();
        let mons = self.engine.monitors.read().map(|g| g.clone()).unwrap_or_default();
        let mut out = format!(
            "Ultra Display {} ({})\nPC: {}\nConnected: {} ({})\nFPS {} | {:.1} Mbps | capture {:.2} ms | encode {:.2} ms | loss {:.1}% | FEC {}%\nEncoder: {}\n",
            env!("CARGO_PKG_VERSION"),
            host_arch(),
            host_name(),
            s.connected.load(Ordering::Relaxed),
            self.engine.connected_device_name.read().map(|g| g.clone()).unwrap_or_default(),
            s.fps.load(Ordering::Relaxed),
            s.bitrate_kbps.load(Ordering::Relaxed) as f32 / 1000.0,
            s.capture_us.load(Ordering::Relaxed) as f32 / 1000.0,
            s.encode_us.load(Ordering::Relaxed) as f32 / 1000.0,
            s.loss_permille.load(Ordering::Relaxed) as f32 / 10.0,
            s.fec_parity_pct.load(Ordering::Relaxed),
            self.engine.encoder_name.read().map(|g| g.clone()).unwrap_or_default(),
        );
        out.push_str(&format!("VDD: {vdd:?}\n"));
        out.push_str(&format!(
            "Extend: {}\nLast error: {}\n",
            self.engine.extend_status.read().map(|g| g.clone()).unwrap_or_default(),
            self.engine.last_auth_error.read().map(|g| g.clone()).unwrap_or_default()
        ));
        for m in mons {
            out.push_str(&format!(
                "Monitor {} {} {}x{} at ({},{}){}\n",
                m.index, m.name, m.width, m.height, m.left, m.top, if m.primary { " primary" } else { "" }
            ));
        }
        out
    }

    fn page_about(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        page_title(ui, "About", "Ultra Display turns your Android tablet into a second screen with pen and touch.");
        card(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(icon) = &self.icon {
                    ui.image((icon.id(), Vec2::splat(72.0)));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new("Ultra Display").size(20.0).strong().color(p.text));
                    muted(ui, format!("Version {}  ·  Windows {}", env!("CARGO_PKG_VERSION"), host_arch()));
                    muted(ui, format!("This PC: {}  ·  port {}", host_name(), self.engine.active_port.load(Ordering::Relaxed)));
                });
            });
        });
        ui.add_space(10.0);
        card(ui, |ui| {
            card_title(ui, "Appearance", None);
            let mut t = self.prefs.theme;
            if segmented(
                ui,
                &mut t,
                &[(ThemeChoice::System, "Match Windows"), (ThemeChoice::Light, "Light"), (ThemeChoice::Dark, "Dark")],
            ) {
                self.prefs.theme = t;
                self.prefs.save();
                ui.ctx().set_theme(theme_pref(t));
            }
        });
        ui.add_space(10.0);
        card(ui, |ui| {
            card_title(ui, "Running in the background", None);
            muted(ui, "Closing this window keeps Ultra Display in the system tray so your tablet can connect any time.");
            if secondary_button(ui, "Exit Ultra Display").clicked() {
                self.quit(ui.ctx());
            }
        });
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        self.tray.quit_requested.store(true, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for UltraApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(500));

        // Tray menu mode switch.
        let mode = self.tray.mode_requested.swap(MODE_NONE, Ordering::Relaxed);
        if mode != MODE_NONE {
            let mut cfg = self.settings();
            cfg.display_mode = if mode == MODE_EXTEND { DisplayModeChoice::Extend } else { DisplayModeChoice::Mirror };
            self.commit_settings(cfg);
        }
        self.handle_tray(ctx);

        if self.last_iface_refresh.elapsed() >= Duration::from_secs(3) {
            self.interfaces = local_interface_summary();
            self.last_iface_refresh = Instant::now();
        }

        let status = self.status();
        self.sync_tray(&status);
        self.top_bar(ctx, &status);
        self.side_nav(ctx);

        let p = palette(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.bg).inner_margin(Margin::symmetric(24.0, 18.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(820.0));
                    match self.page {
                        Page::Home => self.page_home(ui, &status),
                        Page::Display => self.page_display(ui),
                        Page::Quality => self.page_quality(ui),
                        Page::Diagnostics => self.page_diagnostics(ui),
                        Page::About => self.page_about(ui),
                    }
                    if self.saved_note_until.map(|t| Instant::now() < t).unwrap_or(false) {
                        ui.add_space(8.0);
                        let applied = if self.engine.stats.connected.load(Ordering::Relaxed) {
                            "Saved. Applied to the current connection."
                        } else {
                            "Saved. Used for the next connection."
                        };
                        ui.label(RichText::new(applied).small().color(p.ok));
                    }
                    ui.add_space(12.0);
                });
            });
    }
}

impl Drop for UltraApp {
    fn drop(&mut self) {
        self.engine.stop.store(true, Ordering::Relaxed);
    }
}

/// Debug builds only: `ULTRA_UI_PAGE=display|quality|diagnostics|about` opens that page (screenshots).
fn start_page() -> Page {
    if !cfg!(debug_assertions) {
        return Page::Home;
    }
    match std::env::var("ULTRA_UI_PAGE").unwrap_or_default().to_ascii_lowercase().as_str() {
        "display" => Page::Display,
        "quality" => Page::Quality,
        "diagnostics" => Page::Diagnostics,
        "about" => Page::About,
        _ => Page::Home,
    }
}

/// Clickable sketch of the PC screen with four places for the tablet.
fn position_picker(ui: &mut Ui, pos: &mut ExtendPosition) -> bool {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(300.0, 170.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let pc = egui::Rect::from_center_size(center, Vec2::new(110.0, 66.0));
    painter.rect(pc, Rounding::same(6.0), p.card_alt, Stroke::new(1.5_f32, p.muted));
    painter.text(pc.center(), egui::Align2::CENTER_CENTER, "PC", egui::FontId::proportional(14.0), p.muted);
    let tab = Vec2::new(64.0, 42.0);
    let gap = 10.0;
    let mut changed = false;
    for (which, c) in [
        (ExtendPosition::Left, egui::pos2(pc.left() - gap - tab.x / 2.0, center.y)),
        (ExtendPosition::Right, egui::pos2(pc.right() + gap + tab.x / 2.0, center.y)),
        (ExtendPosition::Above, egui::pos2(center.x, pc.top() - gap - tab.y / 2.0)),
        (ExtendPosition::Below, egui::pos2(center.x, pc.bottom() + gap + tab.y / 2.0)),
    ] {
        let r = egui::Rect::from_center_size(c, tab);
        let id = ui.id().with(("pos", which.as_str()));
        let resp = ui.interact(r, id, Sense::click());
        let selected = *pos == which;
        let (fill, stroke) = if selected {
            (p.accent, Stroke::new(1.5_f32, p.accent))
        } else if resp.hovered() {
            (p.info_bg, Stroke::new(1.5_f32, p.accent))
        } else {
            (Color32::TRANSPARENT, Stroke::new(1.0_f32, p.border))
        };
        painter.rect(r, Rounding::same(6.0), fill, stroke);
        painter.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            "Tablet",
            egui::FontId::proportional(12.0),
            if selected { p.on_accent } else { p.muted },
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() && !selected {
            *pos = which;
            changed = true;
        }
    }
    changed
}

/// Turns a host error ("EXTEND_DRIVER_BLOCKED: ...", "Extend mode unavailable: ...") into words.
fn friendly_error(raw: &str) -> (String, String) {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("secure boot") || lower.contains("extend_driver_blocked") {
        (
            "Second screen isn't available on this PC".into(),
            "Windows blocks the virtual display here. Plug in an HDMI or USB-C dummy plug or a monitor, or use Mirror.".into(),
        )
    } else if lower.contains("not installed") || lower.contains("extend_no_driver") {
        if lower.contains("restart") {
            ("Restart your PC to finish setup".into(), "The virtual display starts after a restart.".into())
        } else {
            (
                "Second screen needs a quick setup".into(),
                "Open Display and select Install, or use Mirror for now.".into(),
            )
        }
    } else if lower.contains("extend") {
        (
            "Couldn't start the second screen".into(),
            format!("{}. Try again, or use Mirror.", raw.trim_end_matches('.')),
        )
    } else {
        ("The last connection failed".into(), raw.to_string())
    }
}

fn is_virtual_adapter(i: &LocalNetInterface) -> bool {
    let text = format!("{} {}", i.name, i.description).to_ascii_lowercase();
    ["vethernet", "wsl", "hyper-v", "virtualbox", "vmware", "virtual adapter"]
        .iter()
        .any(|k| text.contains(k))
}

fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// Starts a second, elevated copy of this exe. Returns true if it launched.
fn relaunch_elevated() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let h = unsafe {
        ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(exe.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    (h.0 as isize) > 32
}
