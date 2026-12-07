use anyhow::Context;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};
use ultra_capture::duplicator::DxgiDuplicator;
use ultra_capture::{enumerate_monitors, CaptureEvent, MonitorInfo};
use ultra_encode::{create_best_encoder, CodecKind, EncoderConfig, VideoEncoder};
use ultra_input::coord_map::MonitorRect;
use ultra_input::InputInjector;
use ultra_net::adb_bridge::spawn_adb_watcher;
use ultra_net::discovery::spawn_discovery_broadcaster;
use ultra_net::transport::{ClientTarget, InboundEvent, NetServer};
use ultra_net::wifi_opt::{HighResTimerGuard, MmcssThreadGuard, WlanMediaStreamingGuard};
use ultra_net::StreamStats;
use ultra_proto::abr::DelayGradientAbr;
use ultra_proto::crypto::{generate_pin_6_digits, Keypair};
use ultra_proto::packet::{ControlHandshake, CursorPos, CursorShape, DiscoveryMonitor};
use ultra_proto::DEFAULT_PORT;
use ultra_vdd::{
    detect_vdd_status, prepare_extend_display, ExtendGuard, ExtendPosition, ExtendRequest,
    ExtendTargetKind, VddStatus,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayModeChoice {
    Mirror,
    Extend,
}

#[derive(Clone)]
pub struct HostSettings {
    pub display_mode: DisplayModeChoice,
    pub extend_position: ExtendPosition,
    pub auto_unload_vdd: bool,
    pub selected_monitor: usize,
    pub target_fps: u32,
    pub max_bitrate_kbps: u32,
    pub prefer_hevc: bool,
    pub hardware_cursor: bool,
    pub raw_lan: bool,
    /// Longest side of the stream in pixels; 0 = use the tablet's choice.
    pub max_long_side: u32,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self {
            display_mode: DisplayModeChoice::Mirror,
            extend_position: ExtendPosition::Right,
            auto_unload_vdd: true,
            selected_monitor: 0,
            target_fps: 120,
            max_bitrate_kbps: 40_000,
            prefer_hevc: true,
            hardware_cursor: true,
            raw_lan: true,
            max_long_side: 0,
        }
    }
}

#[allow(dead_code)]
pub struct EngineHandle {
    pub stats: Arc<StreamStats>,
    pub adb_present: Arc<AtomicBool>,
    pub monitors: Arc<RwLock<Vec<MonitorInfo>>>,
    pub vdd_status: Arc<RwLock<VddStatus>>,
    pub settings: Arc<RwLock<HostSettings>>,
    pub connected_device_name: Arc<RwLock<String>>,
    pub encoder_name: Arc<RwLock<String>>,
    pub pairing_pin: Arc<RwLock<String>>,
    pub host_pubkey_b64: String,
    pub active_port: Arc<AtomicU16>,
    pub last_auth_error: Arc<RwLock<String>>,
    /// What Extend Mode is currently doing (target monitor, fallbacks), for the dashboard.
    pub extend_status: Arc<RwLock<String>>,
    pub stop: Arc<AtomicBool>,
    pub force_idr: Arc<AtomicBool>,
    pub config_dirty: Arc<AtomicBool>,
    pub disconnect_requested: Arc<AtomicBool>,
    pub regenerate_pin: Arc<AtomicBool>,
}

pub fn start_engine() -> EngineHandle {
    let initial_monitors = enumerate_monitors().unwrap_or_default();
    let initial_vdd = detect_vdd_status(&initial_monitors);

    let disc_mons: Vec<DiscoveryMonitor> = initial_monitors
        .iter()
        .map(|m| DiscoveryMonitor {
            index: m.index,
            name: m.name.clone(),
            width: m.width,
            height: m.height,
            hz: 60,
            primary: m.primary,
        })
        .collect();

    let host_keypair = Keypair::generate();
    let host_pubkey_b64 = host_keypair.public_b64();
    let pairing_pin = Arc::new(RwLock::new(generate_pin_6_digits()));

    let stop = Arc::new(AtomicBool::new(false));
    let adb_present = Arc::new(AtomicBool::new(false));
    let vdd_installed = Arc::new(AtomicBool::new(initial_vdd.installed));
    let vdd_blocked = Arc::new(AtomicBool::new(
        initial_vdd.blocked_by_policy && !initial_vdd.extend_available(),
    ));
    let encrypted = Arc::new(AtomicBool::new(false));
    let disc_mons_arc = Arc::new(RwLock::new(disc_mons));
    let active_port = Arc::new(AtomicU16::new(DEFAULT_PORT));
    let stats = StreamStats::shared();

    let _ = spawn_discovery_broadcaster(
        stop.clone(),
        disc_mons_arc.clone(),
        vdd_installed.clone(),
        vdd_blocked.clone(),
        encrypted.clone(),
        host_pubkey_b64.clone(),
        active_port.clone(),
        stats.clone(),
    );
    let _ = spawn_adb_watcher(stop.clone(), adb_present.clone(), active_port.clone(), DEFAULT_PORT);

    let handle = EngineHandle {
        stats,
        adb_present,
        monitors: Arc::new(RwLock::new(initial_monitors)),
        vdd_status: Arc::new(RwLock::new(initial_vdd)),
        settings: Arc::new(RwLock::new(HostSettings::default())),
        connected_device_name: Arc::new(RwLock::new(String::from("Waiting for device..."))),
        encoder_name: Arc::new(RwLock::new(String::from("Idle"))),
        pairing_pin: pairing_pin.clone(),
        host_pubkey_b64,
        active_port: active_port.clone(),
        last_auth_error: Arc::new(RwLock::new(String::new())),
        extend_status: Arc::new(RwLock::new(String::new())),
        stop: stop.clone(),
        force_idr: Arc::new(AtomicBool::new(false)),
        config_dirty: Arc::new(AtomicBool::new(false)),
        disconnect_requested: Arc::new(AtomicBool::new(false)),
        regenerate_pin: Arc::new(AtomicBool::new(false)),
    };

    let stats_c = handle.stats.clone();
    let monitors = handle.monitors.clone();
    let vdd_status = handle.vdd_status.clone();
    let settings = handle.settings.clone();
    let connected_name = handle.connected_device_name.clone();
    let encoder_name = handle.encoder_name.clone();
    let force_idr = handle.force_idr.clone();
    let config_dirty = handle.config_dirty.clone();
    let disconnect_requested = handle.disconnect_requested.clone();
    let regenerate_pin = handle.regenerate_pin.clone();
    let last_auth_error = handle.last_auth_error.clone();
    let last_auth_error_on_fail = last_auth_error.clone();
    let extend_status = handle.extend_status.clone();

    std::thread::Builder::new()
        .name("ultra-session".into())
        .spawn(move || {
            if let Err(e) = run_session_loop(
                stop,
                stats_c,
                monitors,
                disc_mons_arc,
                vdd_status,
                vdd_installed,
                vdd_blocked,
                encrypted,
                settings,
                host_keypair,
                pairing_pin,
                active_port,
                connected_name,
                encoder_name,
                last_auth_error,
                extend_status,
                force_idr,
                config_dirty,
                disconnect_requested,
                regenerate_pin,
            ) {
                error!(err = %e, "session loop exited with error");
                if let Ok(mut err_g) = last_auth_error_on_fail.write() {
                    *err_g = format!("Host network error: {e}");
                }
            }
        })
        .expect("spawn session loop");

    handle
}

struct ActivePipeline {
    // Field order is drop order: the encoder must shut down (see MfVideoEncoder's Drop) before
    // the duplicator releases the D3D device and the NV12 textures the encoder may still read.
    encoder: Box<dyn VideoEncoder>,
    duplicator: DxgiDuplicator,
    abr: DelayGradientAbr,
    injector: InputInjector,
    codec: CodecKind,
    fps: u32,
}

fn init_pipeline(
    mon: &MonitorInfo,
    hs: &ControlHandshake,
    host_cfg: &HostSettings,
    peer: &ClientTarget,
) -> anyhow::Result<ActivePipeline> {
    let want_hevc = host_cfg.prefer_hevc && hs.codecs.iter().any(|c| c.eq_ignore_ascii_case("hevc"));
    let codec = if want_hevc {
        CodecKind::Hevc
    } else {
        CodecKind::H264
    };
    let req_w = if hs.width > 0 { hs.width } else { mon.width };
    let req_h = if hs.height > 0 { hs.height } else { mon.height };
    let (req_w, req_h) = cap_to_long_side(req_w, req_h, host_cfg.max_long_side);
    let fps = hs.fps.clamp(30, 144).min(host_cfg.target_fps.max(30));

    let duplicator = DxgiDuplicator::new(mon.adapter_index, mon.output_index, req_w, req_h)
        .context("DxgiDuplicator::new")?;

    let max_kbps = hs.max_bitrate_kbps.min(host_cfg.max_bitrate_kbps).max(4_000);
    let enc_cfg = EncoderConfig {
        width: duplicator.out_width,
        height: duplicator.out_height,
        fps,
        bitrate_bps: max_kbps * 1000,
        codec,
    };
    let encoder = create_best_encoder(&duplicator.d3d_device, &enc_cfg)?;
    let actual_codec = encoder.codec();
    let abr = DelayGradientAbr::new(max_kbps * 1000, peer.link_kind());
    let injector = InputInjector::new(monitor_rect(mon));

    Ok(ActivePipeline {
        duplicator,
        encoder,
        abr,
        injector,
        codec: actual_codec,
        fps,
    })
}

fn monitor_rect(mon: &MonitorInfo) -> MonitorRect {
    MonitorRect {
        left: mon.left,
        top: mon.top,
        right: mon.left + mon.width as i32,
        bottom: mon.top + mon.height as i32,
    }
}

/// A handshake reply that carries no stream (rejections and errors).
fn host_reject(host_pubkey_b64: &str, mode: &str, pos: ExtendPosition, raw_lan: bool, error: String) -> ControlHandshake {
    ControlHandshake {
        role: "host".into(),
        mode: mode.into(),
        width: 0,
        height: 0,
        fps: 0,
        codecs: vec![],
        max_bitrate_kbps: 0,
        device_name: ultra_net::discovery::host_name(),
        pub_key_b64: host_pubkey_b64.to_string(),
        pin_proof: String::new(),
        raw_lan,
        monitor_index: 0,
        extend_position: pos.as_str().into(),
        error,
    }
}

/// The handshake ack describing a running stream.
#[allow(clippy::too_many_arguments)]
fn stream_ack(
    pipe: &ActivePipeline,
    extend: bool,
    host_pubkey_b64: &str,
    max_bitrate_kbps: u32,
    raw_lan: bool,
    monitor_index: usize,
    pos: ExtendPosition,
) -> ControlHandshake {
    ControlHandshake {
        role: "host".into(),
        mode: if extend { "extend".into() } else { "mirror".into() },
        width: pipe.duplicator.out_width,
        height: pipe.duplicator.out_height,
        fps: pipe.fps,
        codecs: vec![match pipe.codec {
            CodecKind::Hevc => "hevc".into(),
            CodecKind::H264 => "h264".into(),
        }],
        max_bitrate_kbps,
        device_name: ultra_net::discovery::host_name(),
        pub_key_b64: host_pubkey_b64.to_string(),
        pin_proof: String::new(),
        raw_lan,
        monitor_index,
        extend_position: pos.as_str().into(),
        error: String::new(),
    }
}

/// True if `b` asks for the same stream as the running session's handshake `a`.
fn same_stream_request(a: &ControlHandshake, b: &ControlHandshake) -> bool {
    a.mode.eq_ignore_ascii_case(&b.mode)
        && a.width == b.width
        && a.height == b.height
        && a.fps == b.fps
        && a.monitor_index == b.monitor_index
        && a.extend_position.eq_ignore_ascii_case(&b.extend_position)
        && a.codecs == b.codecs
}

/// Ends Extend Mode: restores the saved desktop layout, or keeps the extended layout
/// when the user turned auto-unload off. Always call after the capture pipeline is dropped.
fn finish_extend(guard: &mut Option<ExtendGuard>, auto_unload: bool, status: &Arc<RwLock<String>>) {
    if let Some(g) = guard.take() {
        if auto_unload {
            drop(g);
        } else {
            g.keep();
        }
    }
    if let Ok(mut st) = status.write() {
        st.clear();
    }
}

/// Sets up the extended monitor. On success returns the monitor index to capture.
fn start_extend(
    req: ExtendRequest,
    guard: &mut Option<ExtendGuard>,
    monitors_arc: &Arc<RwLock<Vec<MonitorInfo>>>,
    status: &Arc<RwLock<String>>,
) -> Result<(usize, Vec<MonitorInfo>), ultra_vdd::ExtendError> {
    let prep = prepare_extend_display(req, guard.take())?;
    for note in &prep.notes {
        warn!(note = %note, "extend mode");
    }
    let target = prep.monitors.iter().find(|m| m.index == prep.target_monitor_index);
    let mut text = match (prep.kind, target) {
        (ExtendTargetKind::VirtualDisplay, Some(m)) => {
            format!("Extending onto virtual display {} ({}x{})", m.name, m.width, m.height)
        }
        (ExtendTargetKind::ExternalDisplay, Some(m)) => {
            format!("Extending onto existing display {} ({}x{})", m.name, m.width, m.height)
        }
        _ => format!("Extending onto {}", prep.target_name),
    };
    for note in &prep.notes {
        text.push('\n');
        text.push_str(note);
    }
    if let Ok(mut st) = status.write() {
        *st = text;
    }
    if let Ok(mut g) = monitors_arc.write() {
        *g = prep.monitors.clone();
    }
    *guard = Some(prep.guard);
    Ok((prep.target_monitor_index, prep.monitors))
}

#[allow(clippy::too_many_arguments)]
fn run_session_loop(
    stop: Arc<AtomicBool>,
    stats: Arc<StreamStats>,
    monitors_arc: Arc<RwLock<Vec<MonitorInfo>>>,
    disc_mons_arc: Arc<RwLock<Vec<DiscoveryMonitor>>>,
    vdd_arc: Arc<RwLock<VddStatus>>,
    vdd_installed_arc: Arc<AtomicBool>,
    vdd_blocked_arc: Arc<AtomicBool>,
    beacon_encrypted_arc: Arc<AtomicBool>,
    settings_arc: Arc<RwLock<HostSettings>>,
    host_keypair: Keypair,
    pairing_pin_arc: Arc<RwLock<String>>,
    active_port_arc: Arc<AtomicU16>,
    connected_name: Arc<RwLock<String>>,
    encoder_name: Arc<RwLock<String>>,
    last_auth_error: Arc<RwLock<String>>,
    extend_status: Arc<RwLock<String>>,
    force_idr: Arc<AtomicBool>,
    config_dirty: Arc<AtomicBool>,
    disconnect_requested: Arc<AtomicBool>,
    regenerate_pin: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    let _mmcss_guard = MmcssThreadGuard::enter_games();
    let _timer_guard = HighResTimerGuard::new();

    let (mut server, bound_port) = NetServer::bind_available(DEFAULT_PORT)?;
    active_port_arc.store(bound_port, Ordering::Relaxed);
    let mut pipeline: Option<ActivePipeline> = None;
    let mut active_hs: Option<(ClientTarget, ControlHandshake)> = None;
    let mut wlan_guard: Option<WlanMediaStreamingGuard> = None;
    let mut extend_guard: Option<ExtendGuard> = None;
    let mut last_ack: Option<ControlHandshake> = None;
    let mut active_monitor_name: Option<String> = None;
    let mut active_extend = false;
    let mut capture_errors = 0u32;
    let mut last_rebuild = Instant::now();
    let mut frame_id = 1u32;
    let mut fps_counter = 0u32;
    let mut fps_timer = Instant::now();
    let mut last_refresh = Instant::now();
    let mut session_start: Option<Instant> = None;
    let mut session_frames_sent = 0u64;
    let mut session_epoch: Option<Instant> = None;
    let host_pubkey_b64 = host_keypair.public_b64();
    let startup_pin = pairing_pin_arc.read().map(|g| g.clone()).unwrap_or_default();
    info!(port = bound_port, pin = %startup_pin, "Ultra Display host ready");

    while !stop.load(Ordering::Relaxed) {
        if regenerate_pin.swap(false, Ordering::Relaxed) {
            if let Ok(mut g) = pairing_pin_arc.write() {
                *g = generate_pin_6_digits();
                info!(pin = %*g, "Regenerated pairing PIN");
            }
        }

        if disconnect_requested.swap(false, Ordering::Relaxed) {
            // Tell the tablet first, so it goes back to its home screen right away instead of
            // waiting for its link-lost timeout. Over Wi-Fi each call sends two copies.
            if let Some((peer, hs)) = &active_hs {
                let mut bye = hs.clone();
                bye.role = "host".into();
                bye.device_name = ultra_net::discovery::host_name();
                bye.error = format!("{}: {}", ultra_proto::HOST_DISCONNECTED, bye.device_name);
                server.send_handshake_ack(peer, &bye);
                server.send_handshake_ack(peer, &bye);
                info!("told the tablet the PC ended the session");
            }
            if let Some(pipe) = &mut pipeline {
                pipe.injector.release_all();
            }
            pipeline = None;
            active_hs = None;
            active_monitor_name = None;
            active_extend = false;
            wlan_guard = None;
            session_start = None;
            session_epoch = None;
            session_frames_sent = 0;
            server.set_session_cipher(None);
            server.set_active_peer(None);
            let auto_unload = settings_arc
                .read()
                .map(|g| g.auto_unload_vdd)
                .unwrap_or(true);
            finish_extend(&mut extend_guard, auto_unload, &extend_status);
            stats.reset_session();
            if let Ok(mut n) = connected_name.write() {
                *n = "Waiting for device...".into();
            }
            if let Ok(mut e) = encoder_name.write() {
                *e = "Idle".into();
            }
        }

        let current_raw_lan = settings_arc.read().map(|g| g.raw_lan).unwrap_or(false);
        beacon_encrypted_arc.store(!current_raw_lan, Ordering::Relaxed);

        if last_refresh.elapsed() >= Duration::from_secs(3) {
            if let Ok(mons) = enumerate_monitors() {
                let vdd = detect_vdd_status(&mons);
                vdd_installed_arc.store(vdd.installed, Ordering::Relaxed);
                // Beacon "blocked" means Extend can't work at all; a dummy plug makes it work.
                vdd_blocked_arc.store(vdd.blocked_by_policy && !vdd.extend_available(), Ordering::Relaxed);
                // Keep pen/touch aligned if the captured monitor moved or changed size.
                if let (Some(pipe), Some(name)) = (&mut pipeline, &active_monitor_name) {
                    if let Some(m) = mons.iter().find(|m| m.name.eq_ignore_ascii_case(name)) {
                        let rect = monitor_rect(m);
                        if pipe.injector.target_monitor() != rect {
                            info!(name = %m.name, "captured monitor moved; updating input mapping");
                            pipe.injector.set_target_monitor(rect);
                        }
                    }
                }
                let disc_mons: Vec<DiscoveryMonitor> = mons
                    .iter()
                    .map(|m| DiscoveryMonitor {
                        index: m.index,
                        name: m.name.clone(),
                        width: m.width,
                        height: m.height,
                        hz: 60,
                        primary: m.primary,
                    })
                    .collect();
                if let Ok(mut g) = monitors_arc.write() {
                    *g = mons;
                }
                if let Ok(mut g) = disc_mons_arc.write() {
                    *g = disc_mons;
                }
                if let Ok(mut g) = vdd_arc.write() {
                    *g = vdd;
                }
            }
            last_refresh = Instant::now();
        }

        // The client re-sends its handshake every 600 ms until acked. While a slow setup
        // (topology change) blocks this loop, those pile up; only the newest per peer matters.
        let mut events: Vec<InboundEvent> = std::iter::from_fn(|| server.try_recv_event()).collect();
        let mut seen_hs: Vec<ClientTarget> = Vec::new();
        for i in (0..events.len()).rev() {
            if let InboundEvent::ClientHandshake { peer, .. } = &events[i] {
                if seen_hs.contains(peer) {
                    events.remove(i);
                } else {
                    seen_hs.push(peer.clone());
                }
            }
        }
        for ev in events {
            match ev {
                InboundEvent::ClientHandshake { peer, handshake } => {
                    // A repeat of the handshake that started the running session (its ack was
                    // still in flight): answer again instead of tearing everything down.
                    if let (Some((active_peer, active)), Some(_), Some(ack)) =
                        (&active_hs, &pipeline, &last_ack)
                    {
                        if *active_peer == peer && same_stream_request(active, &handshake) {
                            debug!(device = %handshake.device_name, "duplicate handshake; re-sending ack");
                            server.send_handshake_ack(&peer, ack);
                            continue;
                        }
                    }
                    info!(device = %handshake.device_name, mode = %handshake.mode, w = handshake.width, h = handshake.height, fps = handshake.fps, "client handshake");
                    let cfg = settings_arc.read().map(|g| g.clone()).unwrap_or_default();
                    let pin = pairing_pin_arc.read().map(|g| g.clone()).unwrap_or_default();

                    let is_adb_tcp = matches!(peer, ClientTarget::TcpAdb);
                    // Direct local network & USB connection — no PIN required.
                    let effective_raw_lan = true;
                    let session_cipher = if !effective_raw_lan {
                        let Ok((cipher, expected_proof)) = host_keypair.derive_session(
                            &handshake.pub_key_b64,
                            &pin,
                            &handshake.pub_key_b64,
                            &host_pubkey_b64,
                        ) else {
                            if let Ok(mut e) = last_auth_error.write() {
                                *e = format!("{} sent missing or invalid public key", handshake.device_name);
                            }
                            let reject = ControlHandshake {
                                role: "host".into(),
                                mode: "mirror".into(),
                                width: 0,
                                height: 0,
                                fps: 0,
                                codecs: vec![],
                                max_bitrate_kbps: 0,
                                device_name: ultra_net::discovery::host_name(),
                                pub_key_b64: host_pubkey_b64.clone(),
                                pin_proof: String::new(),
                                raw_lan: false,
                                monitor_index: 0,
                                extend_position: cfg.extend_position.as_str().into(),
                                error: "INVALID_PIN".into(),
                            };
                            server.send_handshake_ack(&peer, &reject);
                            continue;
                        };
                        if handshake.pin_proof != expected_proof {
                            let need_challenge = handshake.pin_proof.is_empty();
                            let err_code = if need_challenge {
                                "NEED_PIN_PROOF"
                            } else {
                                warn!(device = %handshake.device_name, "rejected client handshake due to PIN mismatch");
                                if let Ok(mut e) = last_auth_error.write() {
                                    *e = format!("Rejected {} — invalid 6-digit PIN", handshake.device_name);
                                }
                                "INVALID_PIN"
                            };
                            let reject = ControlHandshake {
                                role: "host".into(),
                                mode: "mirror".into(),
                                width: 0,
                                height: 0,
                                fps: 0,
                                codecs: vec![],
                                max_bitrate_kbps: 0,
                                device_name: ultra_net::discovery::host_name(),
                                pub_key_b64: host_pubkey_b64.clone(),
                                pin_proof: String::new(),
                                raw_lan: false,
                                monitor_index: 0,
                                extend_position: cfg.extend_position.as_str().into(),
                                error: err_code.into(),
                            };
                            server.send_handshake_ack(&peer, &reject);
                            continue;
                        }
                        if let Ok(mut e) = last_auth_error.write() {
                            e.clear();
                        }
                        Some(Arc::new(cipher))
                    } else {
                        if let Ok(mut e) = last_auth_error.write() {
                            e.clear();
                        }
                        None
                    };

                    // The client's explicit choice wins; the host setting is only the default.
                    let want_extend = if handshake.mode.trim().is_empty() {
                        cfg.display_mode == DisplayModeChoice::Extend
                    } else {
                        handshake.mode.eq_ignore_ascii_case("extend")
                    };
                    let extend_pos = if cfg.display_mode == DisplayModeChoice::Extend {
                        cfg.extend_position
                    } else {
                        ExtendPosition::from_str_lossy(&handshake.extend_position)
                    };
                    let stream_fps = handshake.fps.clamp(30, 144).min(cfg.target_fps.max(30));
                    let mode_str = if want_extend { "extend" } else { "mirror" };

                    // Release the previous stream (DXGI duplication + encoder) before the desktop layout changes.
                    if let Some(prev) = &mut pipeline {
                        prev.injector.release_all();
                    }
                    pipeline = None;
                    active_hs = None;
                    active_monitor_name = None;
                    active_extend = false;

                    let mut mons = monitors_arc.read().map(|g| g.clone()).unwrap_or_default();
                    let mon_idx = if want_extend {
                        let cap = settings_arc.read().map(|g| g.max_long_side).unwrap_or(0);
                        let (ext_w, ext_h) =
                            extend_size_capped(handshake.width, handshake.height, cap);
                        let req = ExtendRequest {
                            width: ext_w,
                            height: ext_h,
                            hz: stream_fps,
                            position: extend_pos,
                            allow_external: true,
                        };
                        match start_extend(req, &mut extend_guard, &monitors_arc, &extend_status) {
                            Ok((idx, fresh)) => {
                                mons = fresh;
                                idx
                            }
                            Err(err) => {
                                warn!(err = %err, code = err.wire_code(), "extend display setup failed");
                                if let Ok(mut e) = last_auth_error.write() {
                                    *e = format!("Extend mode unavailable: {err}");
                                }
                                if let Ok(mut st) = extend_status.write() {
                                    *st = format!("Extend mode unavailable: {err}");
                                }
                                server.send_handshake_ack(
                                    &peer,
                                    &host_reject(&host_pubkey_b64, "extend", extend_pos, effective_raw_lan, err.wire_error()),
                                );
                                continue;
                            }
                        }
                    } else {
                        finish_extend(&mut extend_guard, cfg.auto_unload_vdd, &extend_status);
                        if let Ok(fresh) = enumerate_monitors() {
                            mons = fresh;
                        }
                        cfg.selected_monitor.min(mons.len().saturating_sub(1))
                    };

                    let pipe_result = match mons.get(mon_idx).cloned() {
                        Some(mon) => init_pipeline(&mon, &handshake, &cfg, &peer).map(|p| (mon, p)),
                        None => Err(anyhow::anyhow!("no monitor to capture")),
                    };
                    match pipe_result {
                        Ok((mon, pipe)) => {
                            server.set_session_cipher(session_cipher);
                            let qos_ok = server.set_active_peer(Some(peer.clone()));
                            let ack = stream_ack(
                                &pipe,
                                want_extend,
                                &host_pubkey_b64,
                                cfg.max_bitrate_kbps,
                                effective_raw_lan,
                                mon_idx,
                                extend_pos,
                            );
                            server.send_handshake_ack(&peer, &ack);
                            last_ack = Some(ack);
                            if cfg.hardware_cursor {
                                if let Some(shape) = pipe.duplicator.latest_cursor_shape() {
                                    let pkt = CursorShape {
                                        shape_id: shape.shape_id,
                                        width: shape.width,
                                        height: shape.height,
                                        hotspot_x: shape.hotspot_x,
                                        hotspot_y: shape.hotspot_y,
                                        rgba: shape.rgba,
                                    };
                                    server.send_cursor_shape(&pkt, 0);
                                    stats.cursor_packets_sent.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            let is_usb_link = is_adb_tcp || peer.is_usb_tether();
                            wlan_guard = if !is_usb_link {
                                let wg = WlanMediaStreamingGuard::activate();
                                stats.wlan_media_mode.store(wg.is_active(), Ordering::Relaxed);
                                Some(wg)
                            } else {
                                stats.wlan_media_mode.store(false, Ordering::Relaxed);
                                None
                            };
                            stats.connected.store(true, Ordering::Relaxed);
                            stats.is_adb_usb.store(is_usb_link, Ordering::Relaxed);
                            stats.encrypted_session.store(!effective_raw_lan, Ordering::Relaxed);
                            stats.extend_mode_active.store(want_extend, Ordering::Relaxed);
                            stats.qos_active.store(qos_ok, Ordering::Relaxed);
                            stats
                                .intra_refresh_active
                                .store(pipe.encoder.supports_intra_refresh(), Ordering::Relaxed);
                            stats
                                .bitrate_kbps
                                .store(pipe.abr.current_bitrate_bps / 1000, Ordering::Relaxed);
                            stats
                                .fec_parity_pct
                                .store(pipe.abr.parity_percent as u32, Ordering::Relaxed);
                            if let Ok(mut n) = connected_name.write() {
                                *n = handshake.device_name.clone();
                            }
                            if let Ok(mut e) = encoder_name.write() {
                                *e = pipe.encoder.backend_name().to_string();
                                stats.stream_width.store(pipe.duplicator.out_width, Ordering::Relaxed);
                                stats.stream_height.store(pipe.duplicator.out_height, Ordering::Relaxed);
                            }
                            // Reflect the session's actual mode in the host dashboard.
                            if let Ok(mut g) = settings_arc.write() {
                                g.display_mode = if want_extend {
                                    DisplayModeChoice::Extend
                                } else {
                                    DisplayModeChoice::Mirror
                                };
                            }
                            active_monitor_name = Some(mon.name.clone());
                            active_extend = want_extend;
                            capture_errors = 0;
                            active_hs = Some((peer, handshake));
                            pipeline = Some(pipe);
                            session_start = Some(Instant::now());
                            session_epoch = Some(Instant::now());
                            frame_id = 1;
                            session_frames_sent = 0;
                            force_idr.store(true, Ordering::Relaxed);
                        }
                        Err(e) => {
                            warn!(err = %format!("{e:#}"), "failed to start capture/encode pipeline");
                            if let Ok(mut err_g) = last_auth_error.write() {
                                *err_g = format!("Capture/encoder init failed: {e:#}");
                            }
                            // No stream started, so put the desktop layout back.
                            finish_extend(&mut extend_guard, true, &extend_status);
                            server.send_handshake_ack(
                                &peer,
                                &host_reject(
                                    &host_pubkey_b64,
                                    mode_str,
                                    extend_pos,
                                    effective_raw_lan,
                                    format!("HOST_PIPELINE_ERROR: {e:#}"),
                                ),
                            );
                        }
                    }
                }
                InboundEvent::Feedback(fb) => {
                    stats
                        .fec_recovered_total
                        .fetch_add(fb.fec_recovered as u64, Ordering::Relaxed);
                    stats
                        .loss_permille
                        .store(fb.loss_permille as u32, Ordering::Relaxed);
                    if fb.request_idr {
                        if let Some(pipe) = &mut pipeline {
                            let _ = pipe.encoder.invalidate_ref_frame();
                        }
                        force_idr.store(true, Ordering::Relaxed);
                    }
                    if let Some(pipe) = &mut pipeline {
                        let (new_bps, parity) = pipe.abr.on_feedback(&fb);
                        let _ = pipe.encoder.set_bitrate(new_bps);
                        stats.bitrate_kbps.store(new_bps / 1000, Ordering::Relaxed);
                        stats.fec_parity_pct.store(parity as u32, Ordering::Relaxed);
                    }
                }
                InboundEvent::Pen(pen) => {
                    if let Some(pipe) = &mut pipeline {
                        let res = pipe.injector.handle_pen(&pen);
                        if pipe.injector.pen_unavailable() {
                            stats.pen_device_failed.store(true, Ordering::Relaxed);
                        }
                        if res.injected > 0 {
                            stats
                                .pen_events_injected
                                .fetch_add(res.injected, Ordering::Relaxed);
                        }
                        if res.uipi_blocked {
                            stats.uipi_blocked_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                InboundEvent::Touch(touch) => {
                    if let Some(pipe) = &mut pipeline {
                        let res = pipe.injector.handle_touch(&touch);
                        if pipe.injector.touch_unavailable() {
                            stats.touch_device_failed.store(true, Ordering::Relaxed);
                        }
                        if res.injected > 0 {
                            stats
                                .touch_events_injected
                                .fetch_add(res.injected, Ordering::Relaxed);
                        }
                        if res.uipi_blocked {
                            stats.uipi_blocked_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                InboundEvent::Relative(rel) => {
                    if let Some(pipe) = &mut pipeline {
                        pipe.injector.handle_relative(&rel);
                    }
                }
                InboundEvent::Ping {
                    peer,
                    seq,
                    timestamp_us,
                } => {
                    server.send_pong(&peer, seq, timestamp_us);
                }
                InboundEvent::Disconnected(disconnected_peer) => {
                    let same_transport = active_hs
                        .as_ref()
                        .map(|(p, _)| {
                            std::mem::discriminant(p) == std::mem::discriminant(&disconnected_peer)
                        })
                        .unwrap_or(false);
                    if !same_transport {
                        continue;
                    }
                    if let Some(pipe) = &mut pipeline {
                        pipe.injector.release_all();
                    }
                    pipeline = None;
                    active_hs = None;
                    active_monitor_name = None;
                    active_extend = false;
                    wlan_guard = None;
                    session_start = None;
                    session_epoch = None;
                    session_frames_sent = 0;
                    server.set_session_cipher(None);
                    server.set_active_peer(None);
                    let auto_unload = settings_arc
                        .read()
                        .map(|g| g.auto_unload_vdd)
                        .unwrap_or(true);
                    finish_extend(&mut extend_guard, auto_unload, &extend_status);
                    stats.reset_session();
                    if let Ok(mut n) = connected_name.write() {
                        *n = "Waiting for device...".into();
                    }
                    if let Ok(mut e) = encoder_name.write() {
                        *e = "Idle".into();
                    }
                }
            }
        }

        if config_dirty.swap(false, Ordering::Relaxed) {
            if let Some((peer, hs)) = active_hs.clone() {
                let cfg = settings_arc.read().map(|g| g.clone()).unwrap_or_default();
                let want_extend = cfg.display_mode == DisplayModeChoice::Extend;
                let stream_fps = hs.fps.clamp(30, 144).min(cfg.target_fps.max(30));
                // Same as the handshake path: direct LAN / USB sessions are unencrypted.
                let effective_raw_lan = true;

                // Drop the old capture before the desktop layout changes.
                if let Some(prev) = &mut pipeline {
                    prev.injector.release_all();
                }
                pipeline = None;
                active_monitor_name = None;

                let mut mons = monitors_arc.read().map(|g| g.clone()).unwrap_or_default();
                let mut extend_ok = false;
                let mon_idx = if want_extend {
                    let (ext_w, ext_h) = extend_size_capped(hs.width, hs.height, cfg.max_long_side);
                    let req = ExtendRequest {
                        width: ext_w,
                        height: ext_h,
                        hz: stream_fps,
                        position: cfg.extend_position,
                        allow_external: true,
                    };
                    match start_extend(req, &mut extend_guard, &monitors_arc, &extend_status) {
                        Ok((idx, fresh)) => {
                            mons = fresh;
                            extend_ok = true;
                            idx
                        }
                        Err(err) => {
                            warn!(err = %err, code = err.wire_code(), "extend switch failed; keeping mirror");
                            if let Ok(mut e) = last_auth_error.write() {
                                *e = format!("Extend mode unavailable, still mirroring: {err}");
                            }
                            if let Ok(mut st) = extend_status.write() {
                                *st = format!("Extend mode unavailable: {err}");
                            }
                            cfg.selected_monitor.min(mons.len().saturating_sub(1))
                        }
                    }
                } else {
                    finish_extend(&mut extend_guard, cfg.auto_unload_vdd, &extend_status);
                    if let Ok(fresh) = enumerate_monitors() {
                        mons = fresh;
                    }
                    cfg.selected_monitor.min(mons.len().saturating_sub(1))
                };
                stats.extend_mode_active.store(extend_ok, Ordering::Relaxed);

                let pipe_result = match mons.get(mon_idx).cloned() {
                    Some(mon) => init_pipeline(&mon, &hs, &cfg, &peer).map(|p| (mon, p)),
                    None => Err(anyhow::anyhow!("no monitor to capture")),
                };
                match pipe_result {
                    Ok((mon, pipe)) => {
                        if let Ok(mut e) = encoder_name.write() {
                            *e = pipe.encoder.backend_name().to_string();
                                stats.stream_width.store(pipe.duplicator.out_width, Ordering::Relaxed);
                                stats.stream_height.store(pipe.duplicator.out_height, Ordering::Relaxed);
                        }
                        let ack = stream_ack(
                            &pipe,
                            extend_ok,
                            &host_pubkey_b64,
                            cfg.max_bitrate_kbps,
                            effective_raw_lan,
                            mon_idx,
                            cfg.extend_position,
                        );
                        server.send_handshake_ack(&peer, &ack);
                        active_monitor_name = Some(mon.name.clone());
                        active_extend = extend_ok;
                        capture_errors = 0;
                        pipeline = Some(pipe);
                        session_frames_sent = 0;
                        force_idr.store(true, Ordering::Relaxed);
                    }
                    Err(e) => {
                        warn!(err = %format!("{e:#}"), "failed to restart capture after a settings change");
                        if let Ok(mut err_g) = last_auth_error.write() {
                            *err_g = format!("Capture/encoder init failed: {e:#}");
                        }
                        server.send_handshake_ack(
                            &peer,
                            &host_reject(
                                &host_pubkey_b64,
                                if extend_ok { "extend" } else { "mirror" },
                                cfg.extend_position,
                                effective_raw_lan,
                                format!("HOST_PIPELINE_ERROR: {e:#}"),
                            ),
                        );
                        active_hs = None;
                        active_extend = false;
                        finish_extend(&mut extend_guard, true, &extend_status);
                        stats.connected.store(false, Ordering::Relaxed);
                    }
                }
            }
        }

        let _ = wlan_guard.as_ref();
        let hw_cursor = settings_arc
            .read()
            .map(|g| g.hardware_cursor)
            .unwrap_or(true);

        let mut rebuild_capture = false;
        if let Some(pipe) = &mut pipeline {
            let acquired = pipe.duplicator.acquire_frame(16);
            if acquired.is_ok() {
                capture_errors = 0;
            }
            match acquired {
                Ok(CaptureEvent::Frame {
                    nv12_texture,
                    timestamp_us,
                    capture_us,
                    cursor,
                    ..
                }) => {
                    stats.capture_us.store(capture_us, Ordering::Relaxed);
                    if hw_cursor {
                        if let Some(c) = cursor {
                            if let Some(shape) = c.shape {
                                server.send_cursor_shape(
                                    &CursorShape {
                                        shape_id: shape.shape_id,
                                        width: shape.width,
                                        height: shape.height,
                                        hotspot_x: shape.hotspot_x,
                                        hotspot_y: shape.hotspot_y,
                                        rgba: shape.rgba,
                                    },
                                    timestamp_us,
                                );
                                stats.cursor_packets_sent.fetch_add(1, Ordering::Relaxed);
                            }
                            server.send_cursor_pos(
                                &CursorPos {
                                    norm_x: c.norm_x,
                                    norm_y: c.norm_y,
                                    visible: c.visible,
                                    shape_id: c.shape_id,
                                },
                                timestamp_us,
                            );
                            stats.cursor_packets_sent.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    let idr = force_idr.swap(false, Ordering::Relaxed);
                    match pipe.encoder.encode_texture(&nv12_texture, idr) {
                        Ok(packets) => {
                            for pkt in packets {
                                stats.encode_us.store(pkt.encode_us, Ordering::Relaxed);
                                let parity = pipe.abr.parity_percent;
                                let is_hevc = pkt.codec == CodecKind::Hevc;
                                match server.send_video_frame(
                                    frame_id,
                                    timestamp_us,
                                    pipe.fps,
                                    pkt.is_idr,
                                    pkt.has_codec_config,
                                    is_hevc,
                                    &pkt.data,
                                    parity,
                                ) {
                                    Ok((_shards, _bytes, pacing_us)) => {
                                        stats.pacing_window_us.store(pacing_us, Ordering::Relaxed);
                                        frame_id = frame_id.wrapping_add(1);
                                        fps_counter += 1;
                                        session_frames_sent += 1;
                                        if session_frames_sent == 1 {
                                            info!(
                                                frame_id,
                                                bytes = pkt.data.len(),
                                                idr = pkt.is_idr,
                                                has_config = pkt.has_codec_config,
                                                is_hevc,
                                                "first encoded video frame transmitted"
                                            );
                                        }
                                        stats.frames_sent.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Err(e) => {
                                        warn!(err = %e, bytes = pkt.data.len(), "send_video_frame failed; lowering bitrate");
                                        let reduced = (pipe.abr.current_bitrate_bps * 3 / 4).max(4_000_000);
                                        pipe.abr.current_bitrate_bps = reduced;
                                        let _ = pipe.encoder.set_bitrate(reduced);
                                        force_idr.store(true, Ordering::Relaxed);
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            warn!(err = %e, "encode_texture error");
                        }
                    }
                }
                Ok(CaptureEvent::CursorOnly { cursor, timestamp_us }) => {
                    if hw_cursor {
                        if let Some(shape) = cursor.shape {
                            server.send_cursor_shape(
                                &CursorShape {
                                    shape_id: shape.shape_id,
                                    width: shape.width,
                                    height: shape.height,
                                    hotspot_x: shape.hotspot_x,
                                    hotspot_y: shape.hotspot_y,
                                    rgba: shape.rgba,
                                },
                                timestamp_us,
                            );
                            stats.cursor_packets_sent.fetch_add(1, Ordering::Relaxed);
                        }
                        server.send_cursor_pos(
                            &CursorPos {
                                norm_x: cursor.norm_x,
                                norm_y: cursor.norm_y,
                                visible: cursor.visible,
                                shape_id: cursor.shape_id,
                            },
                            timestamp_us,
                        );
                        stats.cursor_packets_sent.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Ok(CaptureEvent::Timeout) => {
                    let want_repeat = force_idr.load(Ordering::Relaxed)
                        || (session_frames_sent == 0
                            && session_start
                                .map(|s| s.elapsed() >= Duration::from_millis(120))
                                .unwrap_or(false));
                    if want_repeat {
                        if let Some(cached) = pipe.duplicator.cached_nv12() {
                            let idr = force_idr.swap(false, Ordering::Relaxed);
                            if let Ok(packets) = pipe.encoder.encode_texture(&cached, idr) {
                                for pkt in packets {
                                    stats.encode_us.store(pkt.encode_us, Ordering::Relaxed);
                                    // Same clock as captured frames, so the tablet's delay
                                    // estimate doesn't jump when a repeat frame is sent.
                                    let ts = pipe.duplicator.clock_us();
                                    let is_hevc = pkt.codec == CodecKind::Hevc;
                                    if let Ok((_, _, pacing_us)) = server.send_video_frame(
                                        frame_id,
                                        ts,
                                        pipe.fps,
                                        pkt.is_idr,
                                        pkt.has_codec_config,
                                        is_hevc,
                                        &pkt.data,
                                        pipe.abr.parity_percent,
                                    ) {
                                        stats.pacing_window_us.store(pacing_us, Ordering::Relaxed);
                                        frame_id = frame_id.wrapping_add(1);
                                        fps_counter += 1;
                                        session_frames_sent += 1;
                                        if session_frames_sent == 1 {
                                            info!(
                                                frame_id,
                                                bytes = pkt.data.len(),
                                                idr = pkt.is_idr,
                                                has_config = pkt.has_codec_config,
                                                is_hevc,
                                                "first encoded video frame transmitted"
                                            );
                                        }
                                        stats.frames_sent.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    capture_errors += 1;
                    if capture_errors == 1 || capture_errors % 60 == 0 {
                        warn!(err = %e, count = capture_errors, "acquire_frame error");
                    }
                    std::thread::sleep(Duration::from_millis(16));
                    // Topology changes reorder DXGI outputs; stale indices never recover on their own.
                    rebuild_capture =
                        capture_errors >= 30 || format!("{e:#}").contains("pipeline must be rebuilt");
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(25));
            // A session whose capture failed to rebuild keeps retrying while the client is connected.
            rebuild_capture = active_hs.is_some() && active_monitor_name.is_some();
        }

        if rebuild_capture && last_rebuild.elapsed() >= Duration::from_secs(1) {
            last_rebuild = Instant::now();
            if let (Some((peer, hs)), Some(name)) = (active_hs.clone(), active_monitor_name.clone()) {
                let cfg = settings_arc.read().map(|g| g.clone()).unwrap_or_default();
                let mons = enumerate_monitors().unwrap_or_default();
                match mons.iter().find(|m| m.name.eq_ignore_ascii_case(&name)).cloned() {
                    Some(mon) => {
                        if let Some(prev) = &mut pipeline {
                            prev.injector.release_all();
                        }
                        pipeline = None;
                        match init_pipeline(&mon, &hs, &cfg, &peer) {
                            Ok(pipe) => {
                                info!(name = %mon.name, "rebuilt capture pipeline for the re-enumerated output");
                                let ack = stream_ack(
                                    &pipe,
                                    active_extend,
                                    &host_pubkey_b64,
                                    cfg.max_bitrate_kbps,
                                    true,
                                    mon.index,
                                    ExtendPosition::from_str_lossy(&hs.extend_position),
                                );
                                server.send_handshake_ack(&peer, &ack);
                                if let Ok(mut g) = monitors_arc.write() {
                                    *g = mons.clone();
                                }
                                if let Ok(mut e) = encoder_name.write() {
                                    *e = pipe.encoder.backend_name().to_string();
                                stats.stream_width.store(pipe.duplicator.out_width, Ordering::Relaxed);
                                stats.stream_height.store(pipe.duplicator.out_height, Ordering::Relaxed);
                                }
                                pipeline = Some(pipe);
                                capture_errors = 0;
                                force_idr.store(true, Ordering::Relaxed);
                            }
                            Err(e) => warn!(err = %format!("{e:#}"), "capture rebuild failed; retrying"),
                        }
                    }
                    None => warn!(name = %name, "captured monitor is not on the desktop; waiting for it"),
                }
            }
        }

        if fps_timer.elapsed() >= Duration::from_secs(1) {
            if let Some(pipe) = &mut pipeline {
                pipe.injector.release_if_stale(Duration::from_millis(1500));
            }
            stats.fps.store(fps_counter, Ordering::Relaxed);
            fps_counter = 0;
            fps_timer = Instant::now();
        }
    }

    Ok(())
}

/// The virtual monitor size for a tablet of `w x h`: at least 1280x720 in the tablet's own
/// orientation (a portrait tablet must not be widened to 1280 px), keeping its aspect.
pub(crate) fn extend_size(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(1), h.max(1));
    let (long, short) = if w >= h { (w, h) } else { (h, w) };
    let scale = (1280.0 / long as f64).max(720.0 / short as f64).max(1.0);
    let long = ((long as f64 * scale).round() as u32 + 1) & !1;
    let short = ((short as f64 * scale).round() as u32 + 1) & !1;
    if w >= h { (long, short) } else { (short, long) }
}

/// Scales `w x h` down (never up) so its longer side is at most `cap`, keeping the shape and
/// even sides. `cap == 0` means no limit. The PC's "Resolution" setting is applied this way, on top
/// of the tablet's own request, so the smaller of the two wins.
pub(crate) fn cap_to_long_side(w: u32, h: u32, cap: u32) -> (u32, u32) {
    let long = w.max(h);
    if cap == 0 || long <= cap || long == 0 {
        return (w, h);
    }
    let scale = cap as f64 / long as f64;
    let sw = (((w as f64 * scale).round() as u32) & !1).max(2);
    let sh = (((h as f64 * scale).round() as u32) & !1).max(2);
    (sw, sh)
}

/// The second-screen size for a request, after the PC's resolution limit.
pub(crate) fn extend_size_capped(w: u32, h: u32, cap: u32) -> (u32, u32) {
    let (cw, ch) = cap_to_long_side(w, h, cap);
    extend_size(cw, ch)
}

#[cfg(test)]
mod extend_size_tests {
    use super::{cap_to_long_side, extend_size, extend_size_capped};

    #[test]
    fn resolution_cap_keeps_shape_and_never_upscales() {
        assert_eq!(cap_to_long_side(2560, 1600, 0), (2560, 1600));
        assert_eq!(cap_to_long_side(2560, 1600, 1920), (1920, 1200));
        assert_eq!(cap_to_long_side(2560, 1600, 1280), (1280, 800));
        assert_eq!(cap_to_long_side(1600, 2560, 1280), (800, 1280));
        // A smaller request than the cap is left alone.
        assert_eq!(cap_to_long_side(1600, 1000, 1920), (1600, 1000));
        assert_eq!(extend_size_capped(2560, 1600, 1600), (1600, 1000));
    }

    #[test]
    fn keeps_tablet_orientation_and_size() {
        assert_eq!(extend_size(2560, 1600), (2560, 1600));
        assert_eq!(extend_size(1600, 2560), (1600, 2560));
        assert_eq!(extend_size(1200, 1920), (1200, 1920));
        // Small phones are scaled up, aspect kept, never widened past their orientation.
        let (w, h) = extend_size(720, 1280);
        assert_eq!((w, h), (720, 1280));
        let (w, h) = extend_size(1080, 600);
        assert!(w >= 1280 && h >= 720 && w > h);
    }
}
