# CLAUDE.md — Ultra Display

Guidance for Claude and developers working in this repository.

## Project Overview

**Ultra Display** turns an Android tablet or phone into a low-latency (up to 120 Hz) Windows second display with native Windows Ink stylus (pressure, tilt, hover, eraser, barrel buttons), 10-point multi-touch, hardware cursor overlay, and trackpad/keyboard shortcuts.

- **Host (Windows 10/11, native x64 & ARM64)**: Rust workspace (`windows/`, edition 2021, `windows` crate `0.58`, `eframe`/`egui` GUI + Win32 tray).
- **Client (Android 8.0+ / API 26–35)**: Kotlin + Jetpack Compose app (`android/`, AGP `8.7.3`, Kotlin `2.0.21`, Gradle `8.11.1`).
- **Transports**: Wi-Fi / LAN / Mobile Hotspot / USB Tethering over UDP (`UDPv1`), and USB Debugging over ADB reverse TCP (`UDTv1`).
- **Connection UX**: Zero-PIN direct LAN connection (1-tap discovered host or manual IP:Port) and automatic connect over USB ADB (`autoConnectUsb` persisted in `SharedPreferences("ultra_display_prefs")`, suppressed on manual exit via `StreamActivity.EXTRA_SUPPRESS_AUTO_CONNECT`).

---

## Repository Layout

```text
windows/                       # Rust Cargo workspace (resolver = "2")
  Cargo.toml
  crates/
    ultra-proto/               # Wire protocol (UDPv1/UDTv1), Cauchy RS FEC, SPS patcher, ABR, X25519/ChaCha20
    ultra-capture/             # DXGI Desktop Duplication, D3D11 VideoProcessor BGRA->NV12 ring, HW cursor
    ultra-encode/              # Media Foundation hardware MFT encoder (HEVC/H.264) + SW fallback + NVENC probe
    ultra-net/                 # NetServer (UDP + ADB TCP), adb reverse watcher, discovery, USB tether, Wi-Fi QoS
    ultra-input/               # Win32 CreateSyntheticPointerDevice (PT_PEN/PT_TOUCH), SendInput mouse/kbd, UIPI
    ultra-vdd/                 # Virtual Display Driver (MttVDD) config/pipe/installer + SetDisplayConfig topology
    ultra-desktop/             # eframe/egui host app (src/ui/{app,theme,widgets}.rs), tray.rs, session.rs (capture/encode/stream),
                               # prefs.rs (%APPDATA%\UltraDisplay\host.ini), selftest.rs (--selftest-extend), build.rs (exe icon + manifest)
android/                       # Kotlin + Jetpack Compose client (applicationId: com.ultradisplay.app)
  app/src/main/java/com/ultradisplay/app/
    MainActivity.kt            # Launcher activity + USB auto-connect exit suppression
    protocol/                  # UltraProtocol.kt, ReedSolomonFec.kt (incl. FrameReassembler), UltraCrypto.kt
    transport/                 # DiscoveryClient.kt, StreamClient.kt, PairedHostStore.kt
    video/                     # LowLatencyDecoder.kt (async MediaCodec -> SurfaceView)
    input/                     # InputController.kt, StylusMath.kt, RemoteKeyboard.kt (tablet keyboard -> PC)
    ui/                        # HomeScreen.kt (Connect), SettingsScreen.kt, Components.kt, AppPrefs.kt (prefs + LaunchExtras + StreamResolution),
                               # StreamActivity.kt (non-exported) + StreamOverlays.kt (overlays), AssistiveFloatingView.kt (floating button,
                               # a plain View so it always claims its touches), AssistiveButton.kt (3x3 Compose menu + shared streamControls), StreamToolbar.kt (toolbar style), CursorOverlayView.kt, theme/Theme.kt
  app/src/test/java/com/ultradisplay/app/
    ProtocolAndFecTest.kt      # Protocol framing, CursorShape RLE, Cauchy FEC, reassembler tests
    StylusMathTest.kt          # Stylus tilt/orientation/pressure math tests
packaging/
  build_release.ps1            # Builds & packages x64/ARM64 zips + signed APK into dist/ (+ optional Inno Setup)
  windows/                     # Install-UltraDisplay.bat, install/uninstall PS1, UltraDisplay.iss
  vdd/                         # install_vdd.{bat,ps1}, uninstall_vdd.ps1, stage_offline_vdd.ps1, offline/{x64,arm64}
docs/
  protocol.md                  # Wire protocol reference (note: source constants are authoritative; see invariants)
  TESTING_GUIDE.md             # Manual QA & troubleshooting guide
dist/                          # Packaged release artifacts (zips + APK)
```

---

## Architecture & Data Flow

1. **Capture (`ultra-capture`)**: `duplicator.rs` uses DXGI Desktop Duplication (`DuplicateOutput1` with fallback to `DuplicateOutput`) on a thread bound via `OpenInputDesktop`/`SetThreadDesktop`. `vproc.rs` converts BGRA to NV12 on the GPU via D3D11 `VideoProcessor` into an 8-texture ring (`NV12_RING_SIZE = 8`, explicit `Flush()`). Hardware cursor shape updates are FNV-1a hashed and RGBA32 RLE-encoded.
2. **Encode (`ultra-encode`)**: `mf_encoder.rs` enumerates hardware Media Foundation MFTs (`HEVC` preferred, `H.264` fallback, software fallback) using `IMFDXGIDeviceManager` for zero-copy GPU input. Runs in strict low-latency IPPP mode (0 B-frames, 2s GOP, 200 KB VBV cap, cached VPS/SPS/PPS prepended to IDRs). `ultra-proto::sps_patcher` strips decoder reorder delay from Annex-B SPS NALs without shrinking DPB below live references.
3. **Network & FEC (`ultra-net`, `ultra-proto` ↔ `StreamClient.kt`, `ReedSolomonFec.kt`)**:
   - `NetServer` (`transport.rs`) binds UDP + loopback TCP on `DEFAULT_PORT = 48790` (auto-fallback `48790..=48800`) with 2 MB `SO_SNDBUF`/`SO_RCVBUF`.
   - `adb_bridge.rs` polls for connected ADB devices and maintains `adb reverse tcp:<port> tcp:<port>`.
   - `discovery.rs` broadcasts JSON beacons on UDP `DISCOVERY_PORT = 48789` across local subnets (`usb_tether.rs` classifies USB RNDIS/NCM vs Wi-Fi/LAN).
   - `wifi_opt.rs` applies `WlanMediaStreamingGuard`, WMM QoS (`QosFlowGuard`), `MmcssThreadGuard`, `HighResTimerGuard`, and `MicroPacer` (smooth burst pacing up to 8–12 ms for large IDRs).
   - `abr.rs` adjusts bitrate and FEC parity % from client `FeedbackTelemetry` delay-gradient and loss metrics.
4. **Decode & Render (`LowLatencyDecoder.kt`, `StreamActivity.kt`, `CursorOverlayView.kt`)**:
   - Async `MediaCodec` decodes directly onto `SurfaceView` (prefers hardware `c2.*`/`OMX.qcom.*`, sets `KEY_LOW_LATENCY = 1` on API 30+).
   - Gates startup and recovery on an IDR frame (`awaitingIdr`) so corrupted partial GOPs are never rendered.
   - `CursorOverlayView` renders the host hardware cursor independently of video frames for sub-frame pointer responsiveness. It is shown only in Trackpad touch mode (`StreamActivity.applyCursorForMode`); there is no setting or menu button for it.
   - Stream controls: Settings > On screen > Controls picks the floating button (`AssistiveFloatingView` + `AssistiveMenu`) or a side toolbar (`StreamToolbar.kt`, wrap-content so only the bar takes touches, tuckable). Both draw the same buttons from `streamControls(...)` in `AssistiveButton.kt`; change that list, not each layout.
5. **Input (`InputController.kt`, `StylusMath.kt` → `ultra-input`)**:
   - Stylus (`PT_PEN`) and multi-touch (`PT_TOUCH`) use native Win32 `CreateSyntheticPointerDevice` + `InjectSyntheticPointerInput` via `PenStateMachine` / `TouchStateMachine`.
   - Relative trackpad mouse and keyboard shortcut chords (`MsgType::RelativeInput`) use `SendInput` (`mouse_kbd.rs`).
   - The Keyboard button opens the tablet's own keyboard through `RemoteKeyboardView` (`input/RemoteKeyboard.kt`, an invisible 1 px editor; visible-password + no suggestions so keys go out at once). Text goes out as `KIND_TEXT` units, Backspace/Enter/arrows as VK chords; a changing composing word is turned into Backspaces + retyped tail (`RemoteKeyMapping.composeDelta`). `StreamActivity` uses `adjustNothing` so the keyboard covers the picture instead of resizing it.
   - UIPI (`ERROR_ACCESS_DENIED`) is detected and surfaced in the Windows host UI.
6. **Display Topology & Extend Mode (`ultra-vdd`, `session.rs`)**:
   - `ultra-vdd/src/lib.rs::prepare_extend_display` snapshots the active topology (`TopologySnapshot`, `QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)`), adds the tablet's mode to `vdd_settings.xml` (path from registry `VDDPATH`) and sends `RELOAD_DRIVER` if it changed, attaches/extends, then sets the VDD monitor's mode with fallback `(w,h,hz) -> (w,h,60) -> position-only`. The returned `ExtendGuard` restores the snapshot when dropped (disconnect, Mirror switch, failure) unless "auto-unload" is off.
   - The VDD monitor is identified exactly via DisplayConfig target info (EDID `MTT`/`0x1337`, "VDD by MTT", path `MTT1337`) and matched to DXGI by GDI name; other indirect displays (spacedesk, GlideX) are never touched. Without a usable VDD, a connected non-indirect external display (dummy plug / physical monitor, found via `list_available_external_targets` = `QDC_ALL_PATHS` + `targetAvailable`, so Duplicate / "PC screen only" count too) is extended onto, switched to the mode `pick_best_mode` chooses for the tablet (exact size, else ≥ half the tablet's pixels with the closest aspect, refresh ≤ requested) and placed at `extend_position`; the `ExtendGuard` snapshot restores layout and mode on disconnect.
   - Beacon `vdd_blocked` means "Extend cannot work" (`blocked_by_policy && !extend_available()`), so a dummy plug clears the tablet's "Extend blocked" warning.
   - Repeated client handshakes (the client re-sends every 600 ms until acked) are coalesced per peer each loop tick, and a handshake identical to the running session's (`same_stream_request`) only re-sends the last ack. Never rebuild the pipeline for a duplicate.
   - Extend failures reach the client as `ControlHandshake.error = "<CODE>: <detail>"` with `EXTEND_DRIVER_BLOCKED` / `EXTEND_NO_DRIVER` / `EXTEND_NOT_ATTACHED` / `EXTEND_TOPOLOGY_FAILED` (legacy `EXTEND_NO_VDD` is no longer sent). The client's handshake `mode` wins over the host GUI default.
   - Disconnect on the PC (Home button or tray) first sends the active peer a `ControlHandshake` with `error = "HOST_DISCONNECTED: <PC name>"` (`ultra_proto::HOST_DISCONNECTED` ↔ `HOST_DISCONNECTED_CODE` in `StreamClient.kt`), twice, so 4 copies over UDP. The tablet acts on the first copy: no error card, `StreamActivity` finishes with `EXTRA_STATUS_MESSAGE`, Home shows a "Disconnected" banner, and USB auto-connect stays suppressed. Without it the tablet waited for its 4 s link-lost timeout (Wi-Fi) or froze (USB).
   - `StreamActivity.kt` displays an in-screen **"Switch to Mirror Mode"** recovery card if the host reports an Extend Mode error in `ControlHandshake.error`.

---

## Build, Test & Packaging Commands

Run from the repository root (`c:\Users\Mikey\Documents\CodingProjects\Ultra Display`) in PowerShell.

### Windows Host (Rust)

Stop any running `ultra-desktop.exe` before building its target architecture (otherwise linking fails with `Access is denied`).

```powershell
# Build ARM64 release (Snapdragon / Windows on ARM)
cargo build --manifest-path "windows/Cargo.toml" --release --target aarch64-pc-windows-msvc

# Build x64 release
cargo build --manifest-path "windows/Cargo.toml" --release --target x86_64-pc-windows-msvc

# Run all Rust workspace unit tests (50 tests across 7 crates; uses loopback UDP & DXGI probe)
# Read-only probe of this PC's VDD / display state:
#   cargo test --manifest-path "windows/Cargo.toml" -p ultra-vdd -- --ignored --nocapture
cargo test --manifest-path "windows/Cargo.toml" --workspace

# Run host with verbose tracing logs
$env:RUST_LOG = "debug"; .\windows\target\aarch64-pc-windows-msvc\release\ultra-desktop.exe
```

### Android Client (Kotlin / Gradle)

Gradle dependencies are cached locally; `--no-daemon --offline` works without network access.

```powershell
# Run JVM unit tests (ProtocolAndFec, StylusMath, StreamResolution, ExtendErrorMapping, HostDisconnect, ConnectUiLogic, RemoteKeyboard) and build signed release APK
Push-Location android
.\gradlew.bat testDebugUnitTest assembleRelease --no-daemon --offline
Pop-Location
```

- Release signing reads `android/keystore/release.properties` (gitignored) or env vars `ULTRA_KEYSTORE_PATH`, `ULTRA_KEYSTORE_PASS`, `ULTRA_KEY_ALIAS`, `ULTRA_KEY_PASS`, falling back to debug signing if absent.
- APK output: `android/app/build/outputs/apk/release/app-release.apk`.

### Full Release Packaging

```powershell
# Builds x64, ARM64, and Android APK, then stages zips + APK into dist/
.\packaging\build_release.ps1

# Repackage existing build outputs into dist/ without recompiling
.\packaging\build_release.ps1 -SkipBuild
```

Produces `dist/UltraDisplay-Windows-x64.zip`, `dist/UltraDisplay-Windows-ARM64.zip`, and `dist/UltraDisplay-Android-v0.1.0.apk` (plus Inno Setup installers if `ISCC.exe` is installed).

### Live Device Testing (ADB)

```powershell
adb install -r dist\UltraDisplay-Android-v0.1.0.apk
adb reverse tcp:48790 tcp:48790
adb logcat -s UltraStream UltraDecoder UltraDiscovery

# Reliable screenshot capture on Windows (avoid `cmd /c "adb exec-out ... > file"` CRLF corruption)
adb shell screencap -p /sdcard/ultra_shot.png
adb pull /sdcard/ultra_shot.png .
```

---

## Cross-Language Protocol & Engineering Invariants

Any change to wire structures, FEC math, or handshake JSON **must** be updated in lockstep between Rust (`windows/crates/ultra-proto/`) and Kotlin (`android/app/src/main/java/com/ultradisplay/app/protocol/`), and verified with both test suites.

- **Authoritative Constants** (prefer source over `docs/protocol.md`, which has minor drift):
  - Header: 16 bytes, little-endian, `MAGIC_VER = 0x5541`, `HEADER_SIZE = 16`, `VIDEO_SHARD_SUBHEADER_SIZE = 12`.
  - Ports: `DISCOVERY_PORT = 48789`, `DEFAULT_PORT = 48790`, `DISCOVERY_MAGIC = "ULTRADISPLAY_V1"`.
  - `UDTv1` (ADB TCP): 4-byte little-endian `u32` packet length prefix + exact `UDPv1` packet bytes.
  - Message types: `0x01` `VideoShard`, `0x02` `CursorPos`, `0x03` `CursorShape`, `0x04` `PenInput`, `0x05` `TouchInput`, `0x06` `FeedbackTelemetry`, `0x07` `ControlHandshake`, `0x08` `Ping`, `0x09` `Pong`, `0x0A` `RelativeInput`.
  - `RelativeInput.kind`: `0` mouse, `1` key chord (mods + VK), `2` text (`KIND_TEXT` / `REL_KIND_TEXT`: one UTF-16 unit in `dx_or_vk`, injected with `KEYEVENTF_UNICODE`).
- **Cauchy Reed-Solomon FEC Invariants (`ultra-proto/src/fec.rs` ↔ `ReedSolomonFec.kt`)**:
  - GF(2^8) primitive polynomial: `0x11D`.
  - Nominal shard payload: `MAX_SHARD_PAYLOAD = 1200` B. For frames exceeding `k = 220` shards, shard payload stretches up to `1400` B (below 1500 B Ethernet MTU).
  - `k <= 220`: Cauchy FEC active (`m <= 64`, `k + m <= 255`, up to ~308 KB keyframes with parity).
  - `220 < k <= 1024`: Fast-path uncoded fragmentation (`m = 0`, up to ~1.4 MB rare scene-cut frames).
  - Android `FrameReassembler` maintains an 8-slot thread-safe ring with dynamic slot array resizing to handle variable `k + m` up to 1024 without dropping concurrent in-flight frames.
- **Crypto / Pairing State**:
  - `ultra-proto/src/crypto.rs` and `UltraCrypto.kt` (X25519 + ChaCha20-Poly1305) are kept intact and unit-tested, while active sessions currently use direct zero-PIN LAN (`raw_lan = true`, no PIN prompts). Do not reintroduce blocking PIN dialogs unless explicitly requested.
- **SPS Patcher (`ultra-proto/src/sps_patcher.rs`)**:
  - When patching H.264/HEVC VUI timing/reordering fields for low latency, always preserve the encoder's actual DPB reference frame count; clamping DPB below live references causes severe inter-frame visual corruption on mobile decoders.

---

## Hardware, OS & Platform Gotchas

- **Qualcomm Adreno / Snapdragon Media Foundation MFT (`mf_encoder.rs`)**:
  - **Media-type ordering**: Output and input `IMFMediaType` (including `1:1` `MF_MT_PIXEL_ASPECT_RATIO`) **must** be configured before setting `ICodecAPI` properties, or Qualcomm's hardware MFT rejects calls with `E_INVALIDARG`.
  - **Async output draining**: Always drain *all* queued `METransformHaveOutput` events into `Vec<EncodedPacket>` per tick; storing only the latest `Option<EncodedPacket>` drops P-frames during 120 Hz bursts and causes artifacts.
  - **Keep `GradualIntraRefresh` and `LTRBufferControl` disabled**: On Adreno hardware MFTs these break `CODECAPI_AVEncVideoForceKeyFrame` and corrupt DPB state. Stick to clean IPPP + 2s GOP + `pending_idr` + 200 KB VBV cap.
- **DXGI duplication after mode/topology changes (`duplicator.rs`)**:
  - `DuplicateOutput(1)` returns `E_ACCESSDENIED` / `NOT_CURRENTLY_AVAILABLE` / `UNSUPPORTED` for ~1 s after a display mode change (seen on Adreno X1-85 extending onto a dummy plug). `duplicate_output_for` retries those for up to 3 s; keep it.
  - The encoder output size is `fit_output_size`: aspect-preserving, never upscaled. The client letterboxes (`StreamActivity.fitViewportToStream` + `StylusMath.fitInside`, the same fit `mapViewToNormalized` assumes). Never scale each axis on its own.
- **Input desktop rights (`duplicator.rs::bind_thread_to_input_desktop`)**: the session thread that owns the duplicator also injects pen/touch/mouse/keys. `OpenInputDesktop` must ask for all desktop rights (`0x01FF`, incl. `DESKTOP_JOURNALPLAYBACK`); with only read/switch rights every `InjectSyntheticPointerInput` / `SendInput` failed with `E_ACCESSDENIED` (0x80070005), so no touch or pen ever reached Windows.
- **Media Foundation encoder teardown (`mf_encoder.rs` `Drop`)**: hardware MFTs are async and keep work items on RTWorkQ. Releasing one without stopping it crashed the PC app seconds after a reconnect or rebuild (access violation on an RTWorkQ thread in `qcvidencarm64xmfthevc8380.dll`). `Drop` flushes, ends streaming, detaches the D3D manager, calls `IMFShutdown::Shutdown` and `IMFActivate::ShutdownObject`. `ActivePipeline` declares `encoder` before `duplicator` so the encoder shuts down before the D3D device and NV12 textures go away. Crash dumps land in `%LOCALAPPDATA%\CrashDumps`.
- **D3D11 GPU Ring Synchronization (`vproc.rs`)**:
  - Keep `NV12_RING_SIZE = 8` and explicit `ID3D11DeviceContext::Flush()` after `VideoProcessorBlt` so asynchronous hardware encoding never reads a texture being overwritten by capture.
- **Java `DatagramPacket` Length Truncation (`StreamClient.kt`, `DiscoveryClient.kt`)**:
  - `DatagramSocket.receive(dp)` mutates `dp.length` to the size of the received datagram and keeps that smaller length for subsequent receives. **Always call `dp.setLength(buf.size)` before every `receive(dp)`** (otherwise a 16-byte `PONG` permanently truncates all subsequent video shards to 16 bytes).
- **Windows UDP connection reset (`transport.rs`)**:
  - A tablet that closes its socket makes Windows report WSAECONNRESET on the next `recv_from` of the shared UDP socket. `disable_udp_connreset` turns that off (`SIO_UDP_CONNRESET` = 0), and the receive loop also `continue`s on reset/abort/refused. Never `break` out of that loop: before this the PC stopped hearing Wi-Fi tablets until restarted.
  - A Wi-Fi peer silent for `UDP_PEER_TIMEOUT` (5 s) is reported once as `Disconnected`, like a closed USB socket. The tablet shows "Lost the connection" after `LINK_LOST_MS` (4 s) without packets.
- **Wi-Fi discovery (`DiscoveryClient.kt`)**: hold a `WifiManager.MulticastLock` while listening (many Wi-Fi chips drop the PC's broadcast otherwise), and ping-sweep the /24 on ports 48790–48792 every 4 s (the host answers any Ping with a Pong) as a fallback. A beacon or Pong from a saved PC's name updates its saved address (`PairedHostStore.refreshAddress`).
- **Palm rejection (`StylusMath.smartRejectsFinger`)**: "Smart" ignores fingers only while the pen hovers/touches and for 150 ms after its last event (500 ms safety timeout for a missing hover-exit). Pen `ACTION_UP` clears `stylusInRange`; `TOOL_TYPE_UNKNOWN` counts as a finger.
- **Resolution**: the tablet asks for a size (Settings > Picture quality > Resolution: 100/75/62.5/50% of its screen, long side ≥ 1280) and the PC caps the long side (Quality > Advanced > Resolution, `max_long_side`, 0 = tablet's choice). The smaller wins (`cap_to_long_side`, `extend_size_capped`), like fps and bitrate. No protocol change: handshake `width`/`height` already mean "the size wanted".
- **Bitrate on Wi-Fi (`abr.rs`)**: Wi-Fi/hotspot start at 60% of the max and ramp up; the delay baseline is re-learned every 200 ticks so clock drift can't pin the bitrate at the floor.
- **Windows UDP Send Hot Path (`transport.rs`)**:
  - Never call `enumerate_local_interfaces()` / `GetAdaptersAddresses` per frame; `active_peer_is_usb_tether` is cached once in `set_active_peer`.
  - Keep 2 MB `SO_SNDBUF`/`SO_RCVBUF` on the host UDP socket to prevent burst drops on large 120 Hz IDR frames.
- **Windows 11 ARM64 Secure Boot + Virtual Display Driver (`ultra-vdd`)**:
  - Official `VirtualDrivers/Virtual-Display-Driver` (`MttVDD` `26.12.3`, staged offline in `packaging/vdd/offline/{x64,arm64}`) is SignPath-signed. On **Windows 11 ARM64 with Secure Boot enabled**, Windows Driver Store rejects it with `0x800B0109` (`CERT_E_UNTRUSTEDROOT`) even when its certificate chain is imported into `LocalMachine\Root` and `TrustedPublisher`.
  - On ARM64 with Secure Boot, Extend Mode requires either a Microsoft WHQL/Attestation-signed display driver, a physical second monitor, or a hardware HDMI/USB-C dummy display plug. `VddStatus::blocked_by_policy` detects this (native ARM64 + `UEFISecureBootEnabled=1` + no `mttvdd.inf_*` in the driver store); the host UI hides the install button and `install_vdd.ps1` exits with code `3` before changing anything. The installer no longer imports certificates into machine trust stores.
  - A Miracast receiver on the tablet is not an alternative: Windows discovers Miracast/MICE sinks only via Wi-Fi Direct vendor IEs, which Android restricts to system apps (`OVERRIDE_WIFI_CONFIG`, `CONFIGURE_WIFI_DISPLAY`).
  - `Start-Process -Verb RunAs` (used by `launch_elevated_vdd_install`) works from the interactive desktop GUI, not from non-interactive background shells.
- **MttVDD Control Pipe (`ultra-vdd/src/pipe_client.rs`)**:
  - `\\.\pipe\MTTVirtualDisplayPipe` is message-mode, one command per connection, UTF-16LE, prefix-matched (`wcsncmp`). Commands are `SETDISPLAYCOUNT <n>` (rewrites `<count>` and reloads) and `RELOAD_DRIVER`; neither replies. `PING` replies with narrow ASCII `PONG`. Never probe the pipe by opening it (that consumes the listening instance); use `WaitNamedPipeW`.
- **Windows Pipeline Teardown (`session.rs`)**:
  - Always drop and recreate capture + encoder pipelines cleanly on reconnect or mode/resolution change so stale DXGI/MFT state is never reused across sessions.
  - Drop the pipeline *before* restoring/changing the display topology (`finish_extend`). After repeated `acquire_frame` errors the session re-resolves the captured output by GDI name and rebuilds, since topology changes reorder DXGI output indices.
- **Win32 DPI & UIPI (`main.rs`, `ultra-input`)**:
  - `enable_per_monitor_dpi_v2()` must run before window creation or coordinate queries.
  - Synthetic pen/touch injection cannot target Administrator windows unless `ultra-desktop.exe` itself runs elevated.

---

## Brand & UI

- Icon source: `assets/brand/ud-monogram-source.png` (UD monogram, already transparent; every icon puts it on a navy `#060A18` tile because the silver D vanishes on white). `python packaging/brand/generate_icons.py` (Pillow) regenerates the exe `.ico`, window/tray PNGs and Android mipmaps/drawables; never hand-edit those outputs.
- Brand colors (from the monogram): cyan `#00C6FF`, blue `#0A84FF`, deep blue `#0047E0`, silver `#A9B8E0` / `#E9EDF8`, navy `#060A18` (launcher background `#060A18`). The old violet slot (`Brand.Violet`, `VIOLET`, `brand_violet`) now holds silver. Both apps follow the system light/dark theme with a System/Light/Dark override (host: About page; Android: Settings > Appearance).
- Write user-facing text in plain words ("Second screen", "USB cable", "Refresh picture"), not protocol terms (VDD, IDR, FEC, ADB). Wire values (`display_mode = "extend"`, error codes) are unchanged.
- Android has no `core-splashscreen` in the offline Gradle cache: the splash uses `values-v31` `windowSplashScreen*` attributes plus a layer-list for API < 31, and `MainActivity` swaps `Theme.UltraDisplay.Launch` for `Theme.UltraDisplay` before `super.onCreate`.
- `ultra-desktop` is a GUI-subsystem exe in release builds; `--selftest-extend [WxH@Hz] [--duplicate]` attaches to the parent console and exits 0 (PASS) or 1.

## Known Issues & Open Items

- **Extend Mode on ARM64 + Secure Boot**: needs a Microsoft-signed IddCx driver (own fork of the MIT VirtualDrivers driver, attestation-signed through Partner Center with an EV certificate). Until then those PCs get `EXTEND_DRIVER_BLOCKED` unless a physical monitor/dummy plug is attached. Dummy-plug Extend is verified end to end on Snapdragon X (Adreno X1-85) + Xiaomi Pad (2560x1600) over USB ADB with an HDP-V105 4K HDMI dummy: it has no 16:10 mode above 1440x900, so it runs 1920x1080@120, letterboxed. Pen/touch placement inside the letterbox is unit-tested but not yet checked with a physical pen. The Extend success path with MttVDD is hardened (clone guard, reload/pipe waits, settings encoding, LUID-remapped restore) but has only been unit-tested; verify it on an x64 PC with `ultra-desktop.exe --selftest-extend` (and `--duplicate`), then a live session.
- **Protocol Doc Drift (`docs/protocol.md`)**: Update the `K (1..=128)` shard cap (`k <= 220` FEC / `k <= 1024` uncoded) and legacy PIN/encryption notes when next revising docs.
