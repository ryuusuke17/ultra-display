mod session;
mod tray;

use eframe::egui;
use session::{start_engine, DisplayModeChoice, EngineHandle};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray::{spawn_tray_icon, TrayCommands};
use ultra_input::enable_per_monitor_dpi_v2;
use ultra_net::discovery::{host_arch, host_name, local_interface_summary};
use ultra_net::usb_tether::{AdapterKind, LocalNetInterface};
use ultra_vdd::{
    find_bundled_vdd_script, launch_elevated_vdd_install, ExtendPosition, VddStatus,
};

struct UltraApp {
    engine: EngineHandle,
    tray_cmds: Arc<TrayCommands>,
    interfaces: Vec<LocalNetInterface>,
    last_iface_refresh: Instant,
    copied_until: Option<Instant>,
    vdd_install_msg: String,
}

impl UltraApp {
    fn new(engine: EngineHandle, tray_cmds: Arc<TrayCommands>) -> Self {
        Self {
            engine,
            tray_cmds,
            interfaces: local_interface_summary(),
            last_iface_refresh: Instant::now(),
            copied_until: None,
            vdd_install_msg: String::new(),
        }
    }

    fn best_pairing_ip(&self) -> String {
        self.interfaces
            .iter()
            .find(|i| i.kind == AdapterKind::UsbTether)
            .or_else(|| self.interfaces.first())
            .map(|i| i.ip.to_string())
            .unwrap_or_else(|| "127.0.0.1".to_string())
    }
}

impl eframe::App for UltraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(250));

        if self.tray_cmds.quit_requested.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.tray_cmds.show_requested.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.tray_cmds.toggle_mode_requested.swap(false, Ordering::Relaxed) {
            if let Ok(mut cfg) = self.engine.settings.write() {
                cfg.display_mode = match cfg.display_mode {
                    DisplayModeChoice::Mirror => DisplayModeChoice::Extend,
                    DisplayModeChoice::Extend => DisplayModeChoice::Mirror,
                };
                self.engine.config_dirty.store(true, Ordering::Relaxed);
            }
        }
        if self.tray_cmds.disconnect_requested.swap(false, Ordering::Relaxed) {
            self.engine.disconnect_requested.store(true, Ordering::Relaxed);
        }

        if self.last_iface_refresh.elapsed() >= Duration::from_secs(3) {
            self.interfaces = local_interface_summary();
            self.last_iface_refresh = Instant::now();
        }

        let connected = self.engine.stats.connected.load(Ordering::Relaxed);
        let is_usb = self.engine.stats.is_adb_usb.load(Ordering::Relaxed);
        let usb_tether_up = self.engine.stats.usb_tether_present.load(Ordering::Relaxed);
        let adb_ready = self.engine.adb_present.load(Ordering::Relaxed);
        let enc_session = self.engine.stats.encrypted_session.load(Ordering::Relaxed);
        let extend_active = self.engine.stats.extend_mode_active.load(Ordering::Relaxed);
        let fps = self.engine.stats.fps.load(Ordering::Relaxed);
        let kbps = self.engine.stats.bitrate_kbps.load(Ordering::Relaxed);
        let cap_us = self.engine.stats.capture_us.load(Ordering::Relaxed);
        let enc_us = self.engine.stats.encode_us.load(Ordering::Relaxed);
        let fec_pct = self.engine.stats.fec_parity_pct.load(Ordering::Relaxed);
        let wlan_on = self.engine.stats.wlan_media_mode.load(Ordering::Relaxed);
        let qos_on = self.engine.stats.qos_active.load(Ordering::Relaxed);
        let ir_on = self.engine.stats.intra_refresh_active.load(Ordering::Relaxed);
        let loss_pm = self.engine.stats.loss_permille.load(Ordering::Relaxed);
        let pacing_us = self.engine.stats.pacing_window_us.load(Ordering::Relaxed);
        let cursor_pkts = self.engine.stats.cursor_packets_sent.load(Ordering::Relaxed);
        let pen_cnt = self.engine.stats.pen_events_injected.load(Ordering::Relaxed);
        let touch_cnt = self.engine.stats.touch_events_injected.load(Ordering::Relaxed);
        let uipi_cnt = self.engine.stats.uipi_blocked_count.load(Ordering::Relaxed);
        let dev_name = self
            .engine
            .connected_device_name
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let enc_name = self
            .engine
            .encoder_name
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();
        let auth_err = self
            .engine
            .last_auth_error
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(format!("Ultra Display Host ({})", host_arch().to_uppercase()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if connected && ui.button("Disconnect Client").clicked() {
                            self.engine.disconnect_requested.store(true, Ordering::Relaxed);
                        }
                    });
                });

                let status_text = if connected {
                    let link = if is_usb { "USB" } else { "Wi-Fi / LAN" };
                    let mode_tag = if extend_active { "Extend" } else { "Mirror" };
                    let sec_tag = if enc_session { "Encrypted" } else { "Direct" };
                    format!("CONNECTED ({link} | {mode_tag} | {sec_tag}) -> {dev_name}")
                } else if adb_ready || usb_tether_up {
                    "USB device detected — open Ultra Display on tablet/phone".to_string()
                } else {
                    "Ready — Waiting for Android client on Wi-Fi, Hotspot, or USB".to_string()
                };
                ui.strong(status_text);
                if !auth_err.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(255, 110, 110), &auth_err);
                }

                ui.add_space(6.0);
                ui.group(|ui| {
                    ui.strong("Connection & Network");
                    let active_port = self.engine.active_port.load(Ordering::Relaxed);
                    ui.horizontal(|ui| {
                        ui.label(format!("PC Name: {}   (Port {active_port})", host_name()));
                        let ip_addr = self.best_pairing_ip();
                        let copy_lbl = if self
                            .copied_until
                            .map(|t| t > Instant::now())
                            .unwrap_or(false)
                        {
                            "Copied IP!"
                        } else {
                            "Copy IP"
                        };
                        if ui.button(copy_lbl).clicked() {
                            ctx.copy_text(ip_addr);
                            self.copied_until = Some(Instant::now() + Duration::from_secs(2));
                        }
                    });
                    if self.interfaces.is_empty() {
                        ui.label(format!("Network: Listening on 0.0.0.0:{active_port}"));
                    } else {
                        for iface in &self.interfaces {
                            ui.label(format!(
                                "  • [{}] {}:{}  ({})",
                                iface.kind.label(),
                                iface.ip,
                                active_port,
                                iface.name
                            ));
                        }
                    }
                    ui.label(
                        egui::RichText::new(
                            "Direct local connection: select this PC on Wi-Fi/LAN or plug in USB — no PIN needed.",
                        )
                        .small()
                        .color(egui::Color32::from_rgb(130, 210, 160)),
                    );
                });

                ui.add_space(6.0);
                ui.group(|ui| {
                    ui.strong("Display Mode & Virtual Display Driver");
                    let mons = self
                        .engine
                        .monitors
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    let vdd = self
                        .engine
                        .vdd_status
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_else(|_| VddStatus::default());
                    if let Ok(mut cfg) = self.engine.settings.write() {
                        ui.horizontal(|ui| {
                            if ui
                                .radio_value(
                                    &mut cfg.display_mode,
                                    DisplayModeChoice::Mirror,
                                    "Mirror Existing Monitor",
                                )
                                .changed()
                            {
                                self.engine.config_dirty.store(true, Ordering::Relaxed);
                            }
                            if ui
                                .radio_value(
                                    &mut cfg.display_mode,
                                    DisplayModeChoice::Extend,
                                    "Extend (Second Monitor)",
                                )
                                .changed()
                            {
                                self.engine.config_dirty.store(true, Ordering::Relaxed);
                            }
                        });

                        if cfg.display_mode == DisplayModeChoice::Mirror {
                            for m in &mons {
                                let label = format!(
                                    "[{}] {} ({}x{}{})",
                                    m.index,
                                    m.name,
                                    m.width,
                                    m.height,
                                    if m.primary { ", Primary" } else { "" }
                                );
                                if ui.radio_value(&mut cfg.selected_monitor, m.index, label).changed()
                                {
                                    self.engine.config_dirty.store(true, Ordering::Relaxed);
                                }
                            }
                        } else {
                            ui.horizontal(|ui| {
                                ui.label("Extend Position:");
                                for (pos, lbl) in [
                                    (ExtendPosition::Right, "Right"),
                                    (ExtendPosition::Left, "Left"),
                                    (ExtendPosition::Above, "Above"),
                                    (ExtendPosition::Below, "Below"),
                                ] {
                                    if ui
                                        .radio_value(&mut cfg.extend_position, pos, lbl)
                                        .changed()
                                    {
                                        self.engine.config_dirty.store(true, Ordering::Relaxed);
                                    }
                                }
                            });
                            ui.checkbox(
                                &mut cfg.auto_unload_vdd,
                                "Restore the original display layout when the tablet disconnects",
                            );
                        }
                    }

                    let driver_state = if vdd.installed {
                        format!("Running ({} virtual monitor(s) active)", vdd.active_virtual_monitors)
                    } else if vdd.blocked_by_policy {
                        "Blocked by Windows (ARM64 + Secure Boot)".to_string()
                    } else if let Some(code) = vdd.problem_code {
                        format!("Installed but not running (Device Manager code {code})")
                    } else if vdd.device_present {
                        "Installed but not running".to_string()
                    } else {
                        "Not installed".to_string()
                    };
                    ui.label(format!(
                        "Virtual Display Driver: {driver_state} | Other secondary displays: {}",
                        vdd.secondary_physical_or_dummy_count
                    ));

                    let extend_status = self
                        .engine
                        .extend_status
                        .read()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    if !extend_status.is_empty() {
                        ui.label(egui::RichText::new(extend_status).small());
                    }

                    if vdd.blocked_by_policy && !vdd.external_available.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(140, 220, 140),
                            format!(
                                "Windows blocks the Virtual Display Driver on this ARM64 + Secure Boot PC, but Extend Mode will use {} (resized to the tablet's resolution while connected).",
                                vdd.external_available.join(", ")
                            ),
                        );
                    } else if vdd.blocked_by_policy {
                        // Installing cannot succeed here: don't offer a button that is certain to fail.
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 204, 102),
                            "This ARM64 PC has Secure Boot on, so Windows only loads Microsoft-signed display drivers and rejects the Virtual Display Driver (0x800B0109). Extend Mode will use a physical second monitor or an HDMI/USB-C dummy plug if one is connected; otherwise the tablet falls back to Mirror.",
                        );
                    } else if !vdd.installed && !vdd.device_present {
                        ui.horizontal(|ui| {
                            if ui.button("Install Virtual Display Driver").clicked() {
                                match find_bundled_vdd_script() {
                                    Some(script) => match launch_elevated_vdd_install(&script) {
                                        Ok(()) => {
                                            self.vdd_install_msg =
                                                "Launched the elevated installer; check its window for the result.".into();
                                        }
                                        Err(e) => {
                                            self.vdd_install_msg = format!("Install error: {e}");
                                        }
                                    },
                                    None => {
                                        self.vdd_install_msg =
                                            "Driver package not bundled with this build (or run: winget install VirtualDrivers.Virtual-Display-Driver)."
                                                .into();
                                    }
                                }
                            }
                        });
                    }
                    if !self.vdd_install_msg.is_empty() {
                        ui.label(&self.vdd_install_msg);
                    }
                });

                ui.add_space(6.0);
                ui.group(|ui| {
                    ui.strong("Stream Tuning");
                    if let Ok(mut cfg) = self.engine.settings.write() {
                        ui.horizontal(|ui| {
                            ui.label("Target FPS:");
                            for f in [60u32, 90, 120] {
                                if ui
                                    .radio_value(&mut cfg.target_fps, f, format!("{f} Hz"))
                                    .changed()
                                {
                                    self.engine.config_dirty.store(true, Ordering::Relaxed);
                                }
                            }
                        });
                        if ui
                            .add(
                                egui::Slider::new(&mut cfg.max_bitrate_kbps, 5_000..=100_000)
                                    .text("Max Bitrate (kbps)"),
                            )
                            .changed()
                        {
                            self.engine.config_dirty.store(true, Ordering::Relaxed);
                        }
                        if ui.checkbox(&mut cfg.prefer_hevc, "Prefer HEVC (H.265)").changed() {
                            self.engine.config_dirty.store(true, Ordering::Relaxed);
                        }
                        ui.checkbox(&mut cfg.hardware_cursor, "Hardware Cursor Separation (24B packets)");
                    }
                    if ui.button("Force Keyframe (IDR)").clicked() {
                        self.engine.force_idr.store(true, Ordering::Relaxed);
                    }
                });

                ui.add_space(6.0);
                ui.group(|ui| {
                    ui.strong("Live Telemetry");
                    ui.label(format!("Encoder: {enc_name}"));
                    ui.label(format!(
                        "FPS: {fps} | Bitrate: {:.1} Mbps | Capture: {:.2} ms | Encode: {:.2} ms | FEC: {fec_pct}% | Loss: {:.1}%",
                        kbps as f32 / 1000.0,
                        cap_us as f32 / 1000.0,
                        enc_us as f32 / 1000.0,
                        loss_pm as f32 / 10.0,
                    ));
                    ui.label(format!(
                        "Wi-Fi Engine: WLAN Media={} | WMM QoS={} | Intra-Refresh={} | Pacing={} us | Cursor pkts={cursor_pkts}",
                        if wlan_on { "ON" } else { "OFF" },
                        if qos_on { "ON" } else { "OFF" },
                        if ir_on { "ON" } else { "OFF" },
                        pacing_us,
                    ));
                    ui.label(format!(
                        "Input: Windows Ink Pen={pen_cnt} | Multi-Touch={touch_cnt}"
                    ));
                    if uipi_cnt > 0 {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 204, 102),
                            "Elevated app detected: run Ultra Display as Administrator to inject pen/touch into Admin windows.",
                        );
                    }
                });
            });
        });
    }
}

impl Drop for UltraApp {
    fn drop(&mut self) {
        self.engine.stop.store(true, Ordering::Relaxed);
    }
}

fn main() -> eframe::Result<()> {
    enable_per_monitor_dpi_v2();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let engine = start_engine();
    let tray_cmds = TrayCommands::shared(engine.stop.clone());
    spawn_tray_icon(tray_cmds.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([600.0, 620.0])
            .with_title("Ultra Display Host"),
        ..Default::default()
    };
    eframe::run_native(
        "Ultra Display",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(UltraApp::new(engine, tray_cmds)))
        }),
    )
}
