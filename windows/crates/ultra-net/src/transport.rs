use crate::usb_tether::{enumerate_local_interfaces, same_ipv4_subnet, AdapterKind};
use crate::wifi_opt::{MicroPacer, QosFlowGuard};
use anyhow::Context;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, UdpSocket};
use std::os::windows::io::AsRawSocket;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};
use windows::Win32::Networking::WinSock::{
    setsockopt, WSAIoctl, SIO_UDP_CONNRESET, SOCKET, SOL_SOCKET, SO_RCVBUF, SO_SNDBUF,
};

/// A Wi-Fi tablet that sends nothing (no feedback, no ping) for this long is treated as gone,
/// the same as a closed USB connection. The client sends feedback every 50 ms and a ping every
/// 250 ms while streaming.
pub const UDP_PEER_TIMEOUT: Duration = Duration::from_secs(5);

/// Last time each UDP address sent us a packet (shared with the receive thread).
type UdpLastSeen = Arc<Mutex<HashMap<SocketAddr, Instant>>>;

/// Windows reports an ICMP "port unreachable" (sent by a tablet whose app closed its socket) as
/// WSAECONNRESET on the *next* recvfrom of the shared UDP socket. Left on, that error used to end
/// the receive thread, so the PC stopped hearing Wi-Fi tablets until Ultra Display restarted.
/// Turning the behaviour off is the documented fix (SIO_UDP_CONNRESET = FALSE).
fn disable_udp_connreset(sock: &UdpSocket) {
    unsafe {
        let raw = SOCKET(sock.as_raw_socket() as usize);
        let off: u32 = 0;
        let mut returned: u32 = 0;
        let rc = WSAIoctl(
            raw,
            SIO_UDP_CONNRESET,
            Some(&off as *const u32 as *const core::ffi::c_void),
            std::mem::size_of::<u32>() as u32,
            None,
            0,
            &mut returned,
            None,
            None,
        );
        if rc != 0 {
            warn!("could not turn off UDP connection-reset reports; relying on the receive loop to skip them");
        }
    }
}
use ultra_proto::abr::{compute_pacing_schedule_us, LinkTransportKind};
use ultra_proto::crypto::{decrypt_packet_payload, encrypt_packet_in_place, SessionCipher};
use ultra_proto::fec::{encode_frame_single_shard, encode_frame_to_packets};
use ultra_proto::packet::{
    encode_ping_pong, flags, wrap_udtv1_frame, ControlHandshake, CursorPos, CursorShape,
    FeedbackTelemetry, MsgType, PacketHeader, PenInput, RelativeInput, TouchInput,
};

#[derive(Debug)]
pub enum InboundEvent {
    ClientHandshake {
        peer: ClientTarget,
        handshake: ControlHandshake,
    },
    Feedback(FeedbackTelemetry),
    Pen(PenInput),
    Touch(TouchInput),
    Relative(RelativeInput),
    Ping {
        peer: ClientTarget,
        seq: u32,
        timestamp_us: u64,
    },
    Disconnected(ClientTarget),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientTarget {
    Udp(SocketAddr),
    TcpAdb,
}

impl ClientTarget {
    pub fn link_kind(&self) -> LinkTransportKind {
        match self {
            ClientTarget::TcpAdb => LinkTransportKind::UsbAdb,
            ClientTarget::Udp(addr) => {
                if is_usb_tether_peer(*addr) {
                    LinkTransportKind::UsbAdb
                } else {
                    LinkTransportKind::WifiLan
                }
            }
        }
    }

    pub fn is_usb_tether(&self) -> bool {
        match self {
            ClientTarget::TcpAdb => false,
            ClientTarget::Udp(addr) => is_usb_tether_peer(*addr),
        }
    }
}

pub fn is_usb_tether_peer(addr: SocketAddr) -> bool {
    let IpAddr::V4(peer_v4) = addr.ip() else {
        return false;
    };
    enumerate_local_interfaces().into_iter().any(|iface| {
        iface.kind == AdapterKind::UsbTether
            && same_ipv4_subnet(iface.ip, peer_v4, iface.prefix_len)
    })
}

type ActiveTcpSender = Arc<RwLock<Option<(u64, Sender<Vec<u8>>)>>>;

pub struct NetServer {
    udp_sock: UdpSocket,
    active_tcp_sender: ActiveTcpSender,
    active_peer: Option<ClientTarget>,
    active_peer_is_usb_tether: bool,
    cipher: Arc<RwLock<Option<Arc<SessionCipher>>>>,
    rx_events: Receiver<InboundEvent>,
    epoch: Instant,
    seq_counter: u32,
    qos: QosFlowGuard,
    pacer: MicroPacer,
    udp_last_seen: UdpLastSeen,
    /// When the current peer became active (a fresh peer gets the full timeout).
    peer_since: Instant,
    /// The timeout disconnect for the current UDP peer was already reported.
    peer_timeout_reported: AtomicBool,
}

impl NetServer {
    pub fn bind_available(start_port: u16) -> anyhow::Result<(Self, u16)> {
        let mut last_err = None;
        for offset in 0..=10u16 {
            let candidate = start_port.saturating_add(offset);
            match Self::bind(candidate) {
                Ok(server) => return Ok((server, candidate)),
                Err(e) => {
                    warn!(port = candidate, err = %e, "port unavailable, trying next");
                    last_err = Some(e);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no available stream port")))
    }

    pub fn bind(port: u16) -> anyhow::Result<Self> {
        let udp_sock = UdpSocket::bind(format!("0.0.0.0:{port}"))
            .with_context(|| format!("failed to bind UDP {port}"))?;
        disable_udp_connreset(&udp_sock);
        let _ = udp_sock.set_nonblocking(true);
        unsafe {
            let raw = SOCKET(udp_sock.as_raw_socket() as usize);
            let buf_sz: i32 = 2 * 1024 * 1024;
            let bytes = buf_sz.to_ne_bytes();
            let _ = setsockopt(raw, SOL_SOCKET, SO_SNDBUF, Some(&bytes));
            let _ = setsockopt(raw, SOL_SOCKET, SO_RCVBUF, Some(&bytes));
        }

        let tcp_listener = TcpListener::bind(format!("127.0.0.1:{port}"))
            .with_context(|| format!("failed to bind ADB TCP 127.0.0.1:{port}"))?;
        let _ = tcp_listener.set_nonblocking(true);

        let (ev_tx, ev_rx) = mpsc::channel::<InboundEvent>();
        let active_tcp_sender: ActiveTcpSender = Arc::new(RwLock::new(None));
        let cipher: Arc<RwLock<Option<Arc<SessionCipher>>>> = Arc::new(RwLock::new(None));

        // Spawn UDP reader thread
        let udp_reader = udp_sock.try_clone()?;
        let _ = udp_reader.set_nonblocking(false);
        let _ = udp_reader.set_read_timeout(Some(Duration::from_millis(50)));
        let udp_ev_tx = ev_tx.clone();
        let udp_cipher = cipher.clone();
        let udp_last_seen: UdpLastSeen = Arc::new(Mutex::new(HashMap::new()));
        let rx_last_seen = udp_last_seen.clone();
        std::thread::Builder::new()
            .name("ultra-udp-rx".into())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                let mut logged_reset = false;
                loop {
                    match udp_reader.recv_from(&mut buf) {
                        Ok((len, src)) => {
                            if let Ok(mut seen) = rx_last_seen.lock() {
                                if seen.len() > 256 {
                                    seen.clear();
                                }
                                seen.insert(src, Instant::now());
                            }
                            Self::dispatch_packet(
                                &buf[..len],
                                ClientTarget::Udp(src),
                                &udp_ev_tx,
                                &udp_cipher,
                            );
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        // A closed tablet socket bounced a packet back (see disable_udp_connreset).
                        // Never let it stop the PC from listening.
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::ConnectionReset
                                    | std::io::ErrorKind::ConnectionAborted
                                    | std::io::ErrorKind::ConnectionRefused
                            ) =>
                        {
                            if !logged_reset {
                                logged_reset = true;
                                debug!(err = %e, "UDP receive reported a reset from a closed client; ignoring");
                            }
                            continue;
                        }
                        Err(e) => {
                            warn!(err = %e, "UDP receive error; retrying");
                            std::thread::sleep(Duration::from_millis(20));
                            continue;
                        }
                    }
                }
            })?;

        // Spawn ADB TCP acceptor + per-connection probe/stream handler
        let tcp_ev_tx = ev_tx;
        let tcp_cipher = cipher.clone();
        let tcp_sender_slot = active_tcp_sender.clone();
        std::thread::Builder::new()
            .name("ultra-adb-tcp".into())
            .spawn(move || {
                Self::tcp_loop(tcp_listener, tcp_sender_slot, tcp_ev_tx, tcp_cipher);
            })?;

        info!(port, "UDP + ADB TCP transport server listening");

        Ok(Self {
            udp_sock,
            active_tcp_sender,
            active_peer: None,
            active_peer_is_usb_tether: false,
            cipher,
            rx_events: ev_rx,
            epoch: Instant::now(),
            seq_counter: 1,
            qos: QosFlowGuard::new(),
            pacer: MicroPacer::new(),
            udp_last_seen,
            peer_since: Instant::now(),
            peer_timeout_reported: AtomicBool::new(false),
        })
    }

    fn tcp_loop(
        listener: TcpListener,
        active_sender: ActiveTcpSender,
        ev_tx: Sender<InboundEvent>,
        cipher: Arc<RwLock<Option<Arc<SessionCipher>>>>,
    ) {
        let _ = listener.set_nonblocking(false);
        let next_conn_id = Arc::new(AtomicU64::new(1));
        for incoming in listener.incoming() {
            match incoming {
                Ok(stream) => {
                    let conn_id = next_conn_id.fetch_add(1, Ordering::Relaxed);
                    let active_sender_c = active_sender.clone();
                    let ev_tx_c = ev_tx.clone();
                    let cipher_c = cipher.clone();
                    std::thread::Builder::new()
                        .name(format!("ultra-adb-conn-{conn_id}"))
                        .spawn(move || {
                            Self::handle_tcp_client(conn_id, stream, active_sender_c, ev_tx_c, cipher_c);
                        })
                        .ok();
                }
                Err(e) => {
                    warn!(err = %e, "TCP accept error");
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }

    fn handle_tcp_client(
        conn_id: u64,
        stream: std::net::TcpStream,
        active_sender: ActiveTcpSender,
        ev_tx: Sender<InboundEvent>,
        cipher: Arc<RwLock<Option<Arc<SessionCipher>>>>,
    ) {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let Ok(write_stream_raw) = stream.try_clone() else {
            return;
        };
        let mut read_stream = stream;
        let direct_writer = Arc::new(Mutex::new(write_stream_raw));

        let mut saw_handshake = false;
        let mut writer_handle: Option<std::thread::JoinHandle<()>> = None;
        let writer_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut len_buf = [0u8; 4];

        loop {
            match read_stream.read_exact(&mut len_buf) {
                Ok(()) => {
                    let pkt_len = u32::from_le_bytes(len_buf) as usize;
                    if pkt_len == 0 || pkt_len > 262_144 {
                        break;
                    }
                    let mut pkt = vec![0u8; pkt_len];
                    if read_stream.read_exact(&mut pkt).is_err() {
                        break;
                    }
                    let Ok((hdr, _)) = PacketHeader::parse(&pkt) else {
                        continue;
                    };
                    if hdr.msg_type == MsgType::Ping {
                        let pong = encode_ping_pong(true, hdr.seq, hdr.timestamp_us);
                        let framed = wrap_udtv1_frame(&pong);
                        if let Ok(mut ws) = direct_writer.lock() {
                            if ws.write_all(&framed).is_err() {
                                break;
                            }
                        }
                        if !saw_handshake {
                            // Still wait briefly in case probe closes cleanly or sends another packet
                            continue;
                        }
                    }
                    if hdr.msg_type == MsgType::ControlHandshake && !saw_handshake {
                        saw_handshake = true;
                        info!(conn_id, "ADB TCP streaming client handshake received");
                        let (tx, rx) = mpsc::channel::<Vec<u8>>();
                        if let Ok(mut slot) = active_sender.write() {
                            *slot = Some((conn_id, tx));
                        }
                        let ws_arc = direct_writer.clone();
                        let stop_c = writer_stop.clone();
                        writer_handle = std::thread::Builder::new()
                            .name(format!("ultra-adb-tx-{conn_id}"))
                            .spawn(move || {
                                while !stop_c.load(Ordering::Relaxed) {
                                    match rx.recv_timeout(Duration::from_millis(25)) {
                                        Ok(out_pkt) => {
                                            let framed = wrap_udtv1_frame(&out_pkt);
                                            if let Ok(mut ws) = ws_arc.lock() {
                                                if ws.write_all(&framed).is_err() {
                                                    break;
                                                }
                                            }
                                        }
                                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                                    }
                                }
                            })
                            .ok();
                    }
                    Self::dispatch_packet(&pkt, ClientTarget::TcpAdb, &ev_tx, &cipher);
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if saw_handshake {
                        // Keep waiting for live client input unless newer TCP session took over
                        let still_active = active_sender
                            .read()
                            .ok()
                            .and_then(|g| g.as_ref().map(|(id, _)| *id == conn_id))
                            .unwrap_or(false);
                        if !still_active {
                            break;
                        }
                    }
                    continue;
                }
                Err(_) => break,
            }
        }

        writer_stop.store(true, Ordering::Relaxed);
        if let Some(h) = writer_handle {
            let _ = h.join();
        }
        if saw_handshake {
            let still_current = if let Ok(mut slot) = active_sender.write() {
                if slot.as_ref().map(|(id, _)| *id == conn_id).unwrap_or(false) {
                    *slot = None;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if still_current {
                info!(conn_id, "ADB TCP streaming client disconnected");
                let _ = ev_tx.send(InboundEvent::Disconnected(ClientTarget::TcpAdb));
            }
        }
    }

    fn dispatch_packet(
        raw: &[u8],
        peer: ClientTarget,
        tx: &Sender<InboundEvent>,
        cipher: &Arc<RwLock<Option<Arc<SessionCipher>>>>,
    ) {
        let Ok((hdr, body)) = PacketHeader::parse(raw) else {
            return;
        };
        if matches!(hdr.msg_type, MsgType::ControlHandshake | MsgType::Ping) {
            match hdr.msg_type {
                MsgType::ControlHandshake => {
                    if let Ok(hs) = ControlHandshake::parse_payload(body) {
                        let _ = tx.send(InboundEvent::ClientHandshake { peer, handshake: hs });
                    }
                }
                MsgType::Ping => {
                    let _ = tx.send(InboundEvent::Ping {
                        peer,
                        seq: hdr.seq,
                        timestamp_us: hdr.timestamp_us,
                    });
                }
                _ => {}
            }
            return;
        }

        let active_cipher = cipher.read().ok().and_then(|g| g.clone());
        let decrypted_owned: Vec<u8>;
        let payload = if let Some(c) = active_cipher {
            if (hdr.flags & flags::ENCRYPTED) == 0 {
                return;
            }
            match decrypt_packet_payload(&c, 1, &hdr, body) {
                Ok(plain) => {
                    decrypted_owned = plain;
                    decrypted_owned.as_slice()
                }
                Err(_) => return,
            }
        } else if (hdr.flags & flags::ENCRYPTED) != 0 {
            return;
        } else {
            body
        };

        match hdr.msg_type {
            MsgType::FeedbackTelemetry => {
                if let Ok(fb) = FeedbackTelemetry::parse_payload(payload) {
                    let _ = tx.send(InboundEvent::Feedback(fb));
                }
            }
            MsgType::PenInput => {
                if let Ok(pen) = PenInput::parse_payload(payload) {
                    let _ = tx.send(InboundEvent::Pen(pen));
                }
            }
            MsgType::TouchInput => {
                if let Ok(touch) = TouchInput::parse_payload(payload) {
                    let _ = tx.send(InboundEvent::Touch(touch));
                }
            }
            MsgType::RelativeInput => {
                if let Ok(rel) = RelativeInput::parse_payload(payload) {
                    let _ = tx.send(InboundEvent::Relative(rel));
                }
            }
            _ => {}
        }
    }

    pub fn try_recv_event(&self) -> Option<InboundEvent> {
        if let Ok(ev) = self.rx_events.try_recv() {
            return Some(ev);
        }
        self.check_udp_peer_timeout()
    }

    /// Reports a silent Wi-Fi tablet as disconnected (once), so the session tears down just like
    /// a closed USB connection instead of streaming into the air forever.
    fn check_udp_peer_timeout(&self) -> Option<InboundEvent> {
        let Some(ClientTarget::Udp(addr)) = self.active_peer.as_ref() else {
            return None;
        };
        if self.peer_timeout_reported.load(Ordering::Relaxed) {
            return None;
        }
        let last = self
            .udp_last_seen
            .lock()
            .ok()
            .and_then(|m| m.get(addr).copied())
            .map(|t| t.max(self.peer_since))
            .unwrap_or(self.peer_since);
        if last.elapsed() < UDP_PEER_TIMEOUT {
            return None;
        }
        self.peer_timeout_reported.store(true, Ordering::Relaxed);
        info!(%addr, "Wi-Fi client went silent; ending its session");
        Some(InboundEvent::Disconnected(ClientTarget::Udp(*addr)))
    }

    pub fn set_session_cipher(&mut self, cipher: Option<Arc<SessionCipher>>) {
        if let Ok(mut guard) = self.cipher.write() {
            *guard = cipher;
        }
    }

    pub fn set_active_peer(&mut self, peer: Option<ClientTarget>) -> bool {
        self.qos.detach(&self.udp_sock);
        let qos_ok = match &peer {
            Some(ClientTarget::Udp(addr)) => self.qos.attach_udp_peer(&self.udp_sock, *addr),
            _ => false,
        };
        self.active_peer_is_usb_tether = peer.as_ref().map(|p| p.is_usb_tether()).unwrap_or(false);
        self.active_peer = peer;
        self.peer_since = Instant::now();
        self.peer_timeout_reported.store(false, Ordering::Relaxed);
        qos_ok
    }

    pub fn send_packet_to(&self, peer: &ClientTarget, packet: &[u8]) {
        match peer {
            ClientTarget::Udp(addr) => {
                let _ = self.udp_sock.send_to(packet, addr);
            }
            ClientTarget::TcpAdb => {
                if let Ok(guard) = self.active_tcp_sender.read() {
                    if let Some((_, tx)) = guard.as_ref() {
                        let _ = tx.send(packet.to_vec());
                    }
                }
            }
        }
    }

    pub fn send_pong(&self, peer: &ClientTarget, seq: u32, timestamp_us: u64) {
        let pong = encode_ping_pong(true, seq, timestamp_us);
        self.send_packet_to(peer, &pong);
    }

    pub fn send_cursor_pos(&mut self, pos: &CursorPos, timestamp_us: u64) {
        if let Some(peer) = &self.active_peer {
            self.seq_counter = self.seq_counter.wrapping_add(1);
            let mut pkt = pos.encode_packet(self.seq_counter, timestamp_us);
            let active_cipher = self.cipher.read().ok().and_then(|g| g.clone());
            if let Some(c) = active_cipher {
                if encrypt_packet_in_place(&c, 0, &mut pkt).is_err() {
                    return;
                }
            }
            self.send_packet_to(peer, &pkt);
        }
    }

    pub fn send_cursor_shape(&mut self, shape: &CursorShape, timestamp_us: u64) {
        if let Some(peer) = &self.active_peer {
            self.seq_counter = self.seq_counter.wrapping_add(1);
            let mut pkt = shape.encode_packet(self.seq_counter, timestamp_us);
            let active_cipher = self.cipher.read().ok().and_then(|g| g.clone());
            if let Some(c) = active_cipher {
                if encrypt_packet_in_place(&c, 0, &mut pkt).is_err() {
                    return;
                }
            }
            self.send_packet_to(peer, &pkt);
        }
    }

    pub fn send_handshake_ack(&mut self, peer: &ClientTarget, hs: &ControlHandshake) {
        self.seq_counter = self.seq_counter.wrapping_add(1);
        let ts = self.epoch.elapsed().as_micros() as u64;
        if let Ok(pkt) = hs.encode_packet(self.seq_counter, ts) {
            self.send_packet_to(peer, &pkt);
            if matches!(peer, ClientTarget::Udp(_)) {
                // Send a redundant UDP ACK copy so a single Wi-Fi packet drop never stalls handshake.
                self.send_packet_to(peer, &pkt);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_video_frame(
        &mut self,
        frame_id: u32,
        timestamp_us: u64,
        fps: u32,
        is_idr: bool,
        has_config: bool,
        is_hevc: bool,
        frame_bytes: &[u8],
        parity_percent: u8,
    ) -> anyhow::Result<(usize, usize, u32)> {
        let Some(peer) = &self.active_peer else {
            return Ok((0, 0, 0));
        };

        let mut base_flags = 0u8;
        if is_idr {
            base_flags |= flags::IDR;
        }
        if has_config {
            base_flags |= flags::CODEC_CONFIG;
        }
        if is_hevc {
            base_flags |= flags::CODEC_HEVC;
        }

        let active_cipher = self.cipher.read().ok().and_then(|g| g.clone());
        let encrypted_buf: Vec<u8>;
        let wire_bytes = if let Some(c) = active_cipher {
            base_flags |= flags::ENCRYPTED;
            encrypted_buf =
                c.encrypt_typed(MsgType::VideoShard as u8, frame_id as u64, 0, frame_bytes)?;
            encrypted_buf.as_slice()
        } else {
            frame_bytes
        };

        if matches!(peer, ClientTarget::TcpAdb) {
            let pkt = encode_frame_single_shard(frame_id, timestamp_us, base_flags, wire_bytes);
            self.send_packet_to(peer, &pkt);
            debug!(
                frame_id,
                shards = 1,
                bytes = wire_bytes.len(),
                total_pacing_us = 0,
                "sent single-shard ADB TCP video frame"
            );
            return Ok((1, wire_bytes.len(), 0));
        }

        let is_adb = self.active_peer_is_usb_tether;
        let (effective_parity, min_parity) = if is_adb {
            (0u8, 0u16)
        } else if is_idr || has_config {
            (parity_percent.max(15), 4u16)
        } else {
            (parity_percent, 1u16)
        };

        let packets = encode_frame_to_packets(
            frame_id,
            timestamp_us,
            base_flags,
            wire_bytes,
            effective_parity,
            min_parity,
        )?;
        let count = packets.len();
        let (burst_gap_us, burst_size) = compute_pacing_schedule_us(count, fps, is_adb);
        let mut total_pacing_us = 0u32;

        for (idx, pkt) in packets.iter().enumerate() {
            self.send_packet_to(peer, pkt);
            if burst_gap_us > 0 && ((idx + 1) % burst_size == 0) && (idx + 1 < count) {
                self.pacer.sleep_us(burst_gap_us);
                total_pacing_us += burst_gap_us;
            }
        }
        debug!(
            frame_id,
            shards = count,
            bytes = wire_bytes.len(),
            total_pacing_us,
            "sent video frame"
        );
        Ok((count, wire_bytes.len(), total_pacing_us))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ultra_proto::crypto::Keypair;
    use ultra_proto::fec::reconstruct_frame;
    use ultra_proto::packet::VideoShardHeader;

    #[test]
    fn end_to_end_encrypted_udp_fec_loopback_benchmark() {
        let host_kp = Keypair::generate();
        let client_kp = Keypair::generate();
        let host_pub = host_kp.public_b64();
        let client_pub = client_kp.public_b64();

        let (host_cipher, host_proof) = host_kp
            .derive_session(&client_pub, "482910", &client_pub, &host_pub)
            .expect("host session");
        let (client_cipher, client_proof) = client_kp
            .derive_session(&host_pub, "482910", &client_pub, &host_pub)
            .expect("client session");
        assert_eq!(host_proof, client_proof);

        let rx_sock = UdpSocket::bind("127.0.0.1:0").expect("bind rx");
        rx_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .expect("timeout");
        let rx_addr = rx_sock.local_addr().expect("local addr");
        let tx_sock = UdpSocket::bind("127.0.0.1:0").expect("bind tx");

        let mut latencies_us = Vec::with_capacity(50);
        let mut recovered_frames = 0usize;

        for frame_idx in 1u32..=50u32 {
            let mut frame = vec![0u8; 24 * 1024];
            for (i, b) in frame.iter_mut().enumerate() {
                *b = ((i as u32).wrapping_mul(31).wrapping_add(frame_idx)) as u8;
            }

            let t0 = Instant::now();
            let encrypted = host_cipher
                .encrypt_typed(MsgType::VideoShard as u8, frame_idx as u64, 0, &frame)
                .expect("encrypt frame");
            let shards = encode_frame_to_packets(
                frame_idx,
                t0.elapsed().as_micros() as u64,
                flags::IDR | flags::ENCRYPTED,
                &encrypted,
                15,
                2,
            )
            .expect("fec shard");

            let mut expected_sent = 0usize;
            for (shard_idx, pkt) in shards.iter().enumerate() {
                // Deterministically drop ~10% of packets to verify Cauchy FEC recovery
                if (frame_idx as usize + shard_idx) % 10 == 0 {
                    continue;
                }
                tx_sock.send_to(pkt, rx_addr).expect("udp send");
                expected_sent += 1;
            }

            let mut k = 0usize;
            let mut m = 0usize;
            let mut total_len = 0usize;
            let mut slots: Vec<Option<Vec<u8>>> = Vec::new();
            let mut buf = [0u8; 2048];

            for _ in 0..expected_sent {
                let (n, _) = rx_sock.recv_from(&mut buf).expect("udp recv");
                let (hdr, body) = PacketHeader::parse(&buf[..n]).expect("parse hdr");
                assert_eq!(hdr.msg_type, MsgType::VideoShard);
                assert_ne!(hdr.flags & flags::ENCRYPTED, 0);
                let (sh, shard_payload) = VideoShardHeader::parse(body).expect("parse shard hdr");
                if slots.is_empty() {
                    k = sh.data_shards as usize;
                    m = sh.parity_shards as usize;
                    total_len = sh.total_frame_len as usize;
                    slots = vec![None; k + m];
                }
                slots[sh.shard_idx as usize] = Some(shard_payload.to_vec());
            }

            let assembled = reconstruct_frame(k, m, total_len, &slots).expect("fec reconstruct");
            let decrypted = client_cipher
                .decrypt_typed(MsgType::VideoShard as u8, frame_idx as u64, 0, &assembled)
                .expect("decrypt frame");
            assert_eq!(decrypted, frame);

            recovered_frames += 1;
            latencies_us.push(t0.elapsed().as_micros() as u64);
        }

        assert_eq!(recovered_frames, 50);
        latencies_us.sort_unstable();
        let median_us = latencies_us[latencies_us.len() / 2];
        let p99_us = latencies_us[(latencies_us.len() * 99) / 100];
        println!(
            "LOOPBACK_BENCHMARK frames=50 loss_simulated=10pct recovered=50 median_us={median_us} p99_us={p99_us}"
        );
        assert!(median_us < 30_000, "median loopback frame time too high: {median_us} us");
    }
}
