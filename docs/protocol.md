# Ultra Display Wire Protocol (`UDPv1` / `UDTv1`)

All multi-byte integers are **little-endian**.

## 1. Transport Framing

- **UDP (`UDPv1`)**: Each UDP datagram carries one complete Ultra Display packet (16-byte header + payload).
- **TCP / ADB (`UDTv1`)**: Stream framing prepends a 4-byte little-endian `u32` packet length (`packet_len`), immediately followed by `packet_len` bytes of the exact `UDPv1` packet.
- **Ports**:
  - `48789` (UDP): Discovery Beacon broadcast/multicast.
  - `48790` (UDP & ADB TCP reverse): Primary ultra-low-latency streaming, control, telemetry, and input channel.

## 2. Common 16-Byte Header

| Offset | Size | Field | Description |
| :--- | :---: | :--- | :--- |
| `0` | 2 | `magic_ver` | `0x5541` (`'U'` = `0x55` high byte, version `1` = `0x41` low byte) |
| `2` | 1 | `msg_type` | `0x01` VideoShard, `0x02` CursorPos, `0x03` CursorShape, `0x04` PenInput, `0x05` TouchInput, `0x06` FeedbackTelemetry, `0x07` ControlHandshake, `0x08` Ping, `0x09` Pong, `0x0A` RelativeInput |
| `3` | 1 | `flags` | Bit 0: `IDR` (`0x01`)<br>Bit 1: `CODEC_CONFIG` (`0x02`)<br>Bit 2: `ENCRYPTED` (`0x04`)<br>Bit 3: `PARITY_SHARD` (`0x08`)<br>Bit 4: `PRIORITY` (`0x10`)<br>Bit 5: `CODEC_HEVC` (`0x20`, `0` = H.264, `1` = HEVC) |
| `4` | 4 | `seq` | Frame ID (for `VideoShard`) or monotonic packet sequence number |
| `8` | 8 | `timestamp_us` | Sender monotonic timestamp in microseconds |

## 3. Message Payloads

### `0x01` VideoShard (+12 byte sub-header = 28 bytes total before payload)
Max shard payload is `1200` bytes (`MAX_SHARD_PAYLOAD = 1200`) to avoid IP fragmentation over Wi-Fi, Hotspot, LAN, and USB Tethering.

| Offset | Size | Field | Description |
| :--- | :---: | :--- | :--- |
| `16` | 2 | `shard_idx` | `0..data_shards` = data shard, `data_shards..data_shards+parity_shards` = parity shard |
| `18` | 2 | `data_shards` | `K` (`1..=128`) |
| `20` | 2 | `parity_shards` | `M` (`0..=64`) |
| `22` | 2 | `reserved` | `0` |
| `24` | 4 | `total_frame_len` | Exact unpadded byte length of the encoded frame |
| `28` | N | `shard_bytes` | Exact `shard_size = ceil(total_frame_len / K)` bytes |

### `0x02` CursorPos (8-byte payload, 24 bytes total)
| Offset | Size | Field | Description |
| :--- | :---: | :--- | :--- |
| `16` | 2 | `norm_x` | Normalized X (`0..=65535`) |
| `18` | 2 | `norm_y` | Normalized Y (`0..=65535`) |
| `20` | 1 | `visible` | `1` if visible, `0` if hidden |
| `21` | 1 | `pad` | `0` |
| `22` | 2 | `shape_id` | Cursor shape cache ID |

### `0x03` CursorShape (14-byte sub-header + payload, single UDP packet <= 1200 B)
| Offset | Size | Field | Description |
| :--- | :---: | :--- | :--- |
| `16` | 2 | `shape_id` | Non-zero FNV-1a shape hash ID |
| `18` | 2 | `width` | Cursor width in pixels |
| `20` | 2 | `height` | Cursor height in pixels |
| `22` | 2 | `hotspot_x` | Hotspot X offset in pixels |
| `24` | 2 | `hotspot_y` | Hotspot Y offset in pixels |
| `26` | 1 | `encoding` | `0` = Raw RGBA8, `1` = RGBA32 RLE |
| `27` | 1 | `pad` | `0` |
| `28` | 2 | `data_len` | Byte length of pixel data |
| `30` | `data_len` | `pixel_data` | Raw RGBA8 or 5-byte RLE runs `[count: u8 (1..=255), r, g, b, a]` |

- **Cross-Language `CursorShape` RLE Test Vector**:
  - `shape_id = 0x1234`, `width = 2`, `height = 2`, `hotspot = (1, 0)`
  - RGBA8 pixels (16 bytes): `ffffffff ffffffff 00000000 000000ff`
  - RLE payload (15 bytes): `02ffffffff010000000001000000ff`

### `0x04` PenInput (16-byte payload, 32 bytes total)
| Offset | Size | Field | Description |
| :--- | :---: | :--- | :--- |
| `16` | 2 | `pen_flags` | Bit 0 `INRANGE`, Bit 1 `INCONTACT`, Bit 2 `DOWN`, Bit 3 `UP`, Bit 4 `ERASER`, Bit 5 `INVERTED`, Bit 6 `BARREL1`, Bit 7 `BARREL2`, Bit 8 `CANCEL` |
| `18` | 2 | `norm_x` | Normalized X (`0..=65535`) |
| `20` | 2 | `norm_y` | Normalized Y (`0..=65535`) |
| `22` | 2 | `pressure` | `0..=1024` |
| `24` | 1 | `tilt_x` | `i8` (`-90..=90` degrees) |
| `25` | 1 | `tilt_y` | `i8` (`-90..=90` degrees) |
| `26` | 2 | `reserved` | `0` |
| `28` | 4 | `client_event_us` | Wrapped `u32` client monotonic µs |

### `0x05` TouchInput (`2 + count * 8` bytes)
- `count: u8` (`0..=10`), `reserved: u8`, followed by `count` entries of `(contact_id: u16, state: u8 [0=down, 1=move, 2=up, 3=cancel], pad: u8, norm_x: u16, norm_y: u16)`.

### `0x06` FeedbackTelemetry (28-byte payload, 44 bytes total)
- `last_frame_id: u32`, `last_frame_send_us: u64`, `last_frame_recv_us: u64`, `loss_permille: u16`, `fec_recovered: u16`, `decode_us: u16`, `request_idr: u8`, `pad: u8`.

### `0x07` ControlHandshake (UTF-8 JSON payload)
```json
{
  "role": "client",
  "mode": "mirror",
  "width": 1920,
  "height": 1080,
  "fps": 120,
  "codecs": ["hevc", "h264"],
  "max_bitrate_kbps": 40000,
  "device_name": "Galaxy Tab S9",
  "pub_key_b64": "",
  "pin_proof": "",
  "raw_lan": false,
  "monitor_index": 0,
  "extend_position": "right",
  "error": ""
}
```

### `0x08` Ping / `0x09` Pong
- Empty payload (uses `seq` and `timestamp_us` in the 16-byte header).

### `0x0A` RelativeInput (12-byte payload, 28 bytes total)
| Offset | Size | Field | Description |
| :--- | :---: | :--- | :--- |
| `16` | 1 | `kind` | `0` = Relative Mouse / Trackpad, `1` = Keyboard Shortcut Chord, `2` = Text (one UTF-16 code unit, typed with `KEYEVENTF_UNICODE`; surrogate pairs as two packets in order; older hosts ignore it) |
| `17` | 1 | `buttons_or_mods` | `kind == 0`: bit 0 `LEFT_DOWN`, bit 1 `LEFT_UP`, bit 2 `RIGHT_DOWN`, bit 3 `RIGHT_UP`, bit 4 `MIDDLE_DOWN`, bit 5 `MIDDLE_UP`<br>`kind == 1`: bit 0 `CTRL`, bit 1 `SHIFT`, bit 2 `ALT`, bit 3 `WIN` |
| `18` | 2 | `dx_or_vk` | `i16` relative X pixels (`kind == 0`), Win32 virtual-key code (`kind == 1`), or raw `u16` UTF-16 code unit (`kind == 2`) |
| `20` | 2 | `dy` | `i16` relative Y pixels |
| `22` | 2 | `wheel_y` | `i16` vertical scroll wheel delta |
| `24` | 2 | `wheel_x` | `i16` horizontal scroll wheel delta |
| `26` | 2 | `reserved` | `0` |

### Discovery Beacon (`UDP 48789`, UTF-8 JSON)
```json
{
  "magic": "ULTRADISPLAY_V1",
  "host_name": "WORKSTATION",
  "udp_port": 48790,
  "tcp_port": 48790,
  "monitors": [{"index": 0, "name": "Primary", "width": 2560, "height": 1440, "hz": 144, "primary": true}],
  "vdd_installed": false,
  "vdd_blocked": false,
  "arch": "x64",
  "encrypted": true,
  "host_pubkey_b64": ""
}
```

`vdd_installed` means the Virtual Display Driver is running. `vdd_blocked` (optional, default `false`) means Windows code-integrity policy refuses the driver (ARM64 with Secure Boot), so Extend Mode only works with a physical second monitor or dummy plug.

### Extend Mode errors (`ControlHandshake.error`)
A host reply with a non-empty `error` carries no stream. Extend errors use `"<CODE>: <human readable detail>"`; match on the code prefix.

| Code | Meaning |
|---|---|
| `EXTEND_DRIVER_BLOCKED` | ARM64 + Secure Boot: Windows only loads Microsoft-signed display drivers. |
| `EXTEND_NO_DRIVER` | Virtual Display Driver not installed (or installed but not started). |
| `EXTEND_NOT_ATTACHED` | Driver running, but the virtual monitor did not join the desktop. |
| `EXTEND_TOPOLOGY_FAILED` | `SetDisplayConfig` refused to extend the desktop. |
| `EXTEND_NO_VDD` | Legacy code from older hosts; treat like `EXTEND_NO_DRIVER`. |
| `HOST_PIPELINE_ERROR: …` | Capture/encoder could not start on the chosen monitor. |

### Pairing URI (`UD1`)
`UD1:<ip>:<port>:<pin>:<host_pubkey_b64>` (used for one-paste / QR manual pairing over Wi-Fi, hotspot, LAN, or USB tethering).

## 4. Cauchy GF($2^8$) Reed-Solomon FEC Specification

- Field: $\text{GF}(2^8)$ with primitive polynomial `0x11D` ($x^8 + x^4 + x^3 + x^2 + 1$) and generator `2`.
- Parity matrix entry for parity row $i \in [0, M)$ and data column $j \in [0, K)$:
  $$E_{i, j} = \text{gf\_inv}((K + i) \oplus j)$$
- All data shards are padded with zero bytes to `shard_size = ceil(total_frame_len / K)` where `K = max(1, ceil(total_frame_len / 1200))`.
- **Cross-Language Test Vector**:
  - Input: `b"UltraDisplay-FEC-Vector-0123456789ABCDEF"` (40 bytes)
  - `K = 4`, `M = 2`, `shard_size = 10`
  - Parity shard `P0` (hex): `02880be4ffeddac5c299`
  - Parity shard `P1` (hex): `85f1250f3ad9ec5a10fe`

## 5. X25519 + ChaCha20-Poly1305 Encrypted Framing

- **Key Agreement**: Client sends ephemeral X25519 `pub_key_b64` in `ControlHandshake`; host replies with host `pub_key_b64`. Both derive `shared = X25519(sk_self, pk_peer)`.
- **Session Key**: `SHA256("ULTRADISPLAY_V1_KEY" || shared || pin.as_bytes())`.
- **PIN Proof**: `Base64(SHA256("ULTRADISPLAY_V1_PIN_PROOF" || shared || pin || client_pub_b64 || host_pub_b64))`. Host verifies `pin_proof` before streaming; mismatch returns `"error": "INVALID_PIN"`.
- **Nonce (12 bytes)**: `[dir_bit, msg_type, 0, 0, seq.to_le_bytes() (8 bytes)]`, where `dir_bit = 0` for Host→Client and `dir_bit = 1` for Client→Host.
- **Frame vs Packet Encryption**:
  - `0x01 VideoShard`: Frame payload is encrypted once **pre-FEC** with `(dir_bit=0, msg_type=0x01, seq=frame_id)`, then FEC-sharded with `flags::ENCRYPTED` (`0x04`) set on every shard header. Receiver reassembles & FEC-recovers, then decrypts once per frame.
  - Other data/control payloads (`0x02`, `0x03`, `0x04`, `0x05`, `0x06`, `0x0A`): Packet payload after the 16-byte header is AEAD-sealed with `flags::ENCRYPTED` set (`Ping`, `Pong`, and `ControlHandshake` remain unencrypted).
- **Cross-Language Crypto Test Vector**:
  - `host_sk = 101112..2f` (32 bytes), `client_sk = 404142..5f` (32 bytes), `pin = "482910"`
  - `host_pub`: `2J47rXlDfb7Z+ENBgwT0YP8Fx/6B/kqVd6gEy5Nn/2Y=`
  - `client_pub`: `eaYx7t4b+cmPEgMs3q3Q56B5OY/HhriMyEbsia+FpRo=`
  - `pin_proof`: `q8Fyj2lRRnfV0qgGK+oc+Vn33IQ9u/7l6E8zWd2pyMY=`
  - `encrypt_typed(msg_type=0x01, seq=7, dir_bit=0, "UltraDisplay-AEAD-Vector")` (hex): `e1f2929932520c1766a43f29f98ff634b6f1ede52177bff2b4ada73240f914f37c2399ff1850e0b8`
