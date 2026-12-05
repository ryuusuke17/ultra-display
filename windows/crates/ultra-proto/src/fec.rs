use crate::packet::{flags, MsgType, PacketHeader, VideoShardHeader};
use crate::{HEADER_SIZE, MAX_SHARD_PAYLOAD, VIDEO_SHARD_SUBHEADER_SIZE};
use std::sync::OnceLock;
use thiserror::Error;

const GF_POLY: u16 = 0x11D;

struct GfTables {
    exp: [u8; 512],
    log: [u8; 256],
    mul: Box<[[u8; 256]; 256]>,
}

static GF: OnceLock<GfTables> = OnceLock::new();

fn gf() -> &'static GfTables {
    GF.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        for i in 0..255 {
            exp[i] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if (x & 0x100) != 0 {
                x ^= GF_POLY;
            }
        }
        for i in 255..512 {
            exp[i] = exp[i - 255];
        }
        let mut mul = Box::new([[0u8; 256]; 256]);
        for a in 1..256 {
            for b in 1..256 {
                mul[a][b] = exp[log[a] as usize + log[b] as usize];
            }
        }
        GfTables { exp, log, mul }
    })
}

#[inline]
pub fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    gf().mul[a as usize][b as usize]
}

#[inline]
pub fn gf_inv(a: u8) -> u8 {
    assert_ne!(a, 0, "cannot invert 0 in GF(2^8)");
    let t = gf();
    t.exp[255 - t.log[a as usize] as usize]
}

#[inline]
fn xor_mul_slice(dst: &mut [u8], coeff: u8, src: &[u8]) {
    if coeff == 0 {
        return;
    }
    if coeff == 1 {
        for (d, s) in dst.iter_mut().zip(src.iter()) {
            *d ^= *s;
        }
        return;
    }
    let row = &gf().mul[coeff as usize];
    for (d, s) in dst.iter_mut().zip(src.iter()) {
        *d ^= row[*s as usize];
    }
}

#[derive(Debug, Error)]
pub enum FecError {
    #[error("frame too large for shard count limit: {0} bytes")]
    FrameTooLarge(usize),
    #[error("invalid shard dimensions k={k}, m={m}")]
    InvalidParams { k: usize, m: usize },
    #[error("not enough shards to reconstruct: have {have}, need {need}")]
    InsufficientShards { have: usize, need: usize },
    #[error("singular Cauchy recovery matrix")]
    SingularMatrix,
}

#[derive(Debug, Clone)]
pub struct EncodedShardPacket {
    pub shard_idx: u16,
    pub is_parity: bool,
    pub bytes: Vec<u8>,
}

pub fn encode_frame_single_shard(
    frame_id: u32,
    timestamp_us: u64,
    base_flags: u8,
    frame_bytes: &[u8],
) -> Vec<u8> {
    let hdr_offset = HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE;
    let mut pkt = vec![0u8; hdr_offset + frame_bytes.len()];
    let hdr = PacketHeader {
        msg_type: MsgType::VideoShard,
        flags: base_flags & !flags::PARITY_SHARD,
        seq: frame_id,
        timestamp_us,
    };
    let _ = hdr.write_to(&mut pkt);
    let sh = VideoShardHeader {
        shard_idx: 0,
        data_shards: 1,
        parity_shards: 0,
        total_frame_len: frame_bytes.len() as u32,
    };
    let _ = sh.write_to(&mut pkt[HEADER_SIZE..]);
    pkt[hdr_offset..].copy_from_slice(frame_bytes);
    pkt
}

/// Encodes a video frame into `K` data shards + `M` Cauchy parity shards, wrapped in UDPv1 packets.
pub fn encode_frame_to_packets(
    frame_id: u32,
    timestamp_us: u64,
    base_flags: u8,
    frame_bytes: &[u8],
    parity_percent: u8,
    min_parity_shards: u16,
) -> Result<Vec<Vec<u8>>, FecError> {
    let total_len = frame_bytes.len().max(1);
    let mut k = total_len.div_ceil(MAX_SHARD_PAYLOAD);
    if k > 220 {
        // Stretch shard payload up to 1400 B (still safely below 1500 B Ethernet MTU)
        // so large 2560x1600 keyframes up to ~308 KB still get full Cauchy FEC, and
        // rare huge scene-cut frames up to ~1.4 MB (k <= 1024) transmit cleanly with m = 0.
        const MAX_LARGE_SHARD_PAYLOAD: usize = 1400;
        k = total_len.div_ceil(MAX_LARGE_SHARD_PAYLOAD);
        if k > 1024 {
            return Err(FecError::FrameTooLarge(frame_bytes.len()));
        }
    }
    let shard_size = total_len.div_ceil(k);
    let m = if k > 220 || (parity_percent == 0 && min_parity_shards == 0) {
        0usize
    } else {
        let pct_shards = (k * parity_percent as usize).div_ceil(100);
        pct_shards
            .max(min_parity_shards as usize)
            .min(64)
            .min(255 - k)
    };
    if m > 0 && k + m > 255 {
        return Err(FecError::InvalidParams { k, m });
    }

    let mut out = Vec::with_capacity(k + m);
    // Data shards
    for j in 0..k {
        let mut pkt = vec![0u8; HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE + shard_size];
        let hdr = PacketHeader {
            msg_type: MsgType::VideoShard,
            flags: base_flags & !flags::PARITY_SHARD,
            seq: frame_id,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut pkt);
        let sh = VideoShardHeader {
            shard_idx: j as u16,
            data_shards: k as u16,
            parity_shards: m as u16,
            total_frame_len: frame_bytes.len() as u32,
        };
        let _ = sh.write_to(&mut pkt[HEADER_SIZE..]);
        let start = j * shard_size;
        let end = (start + shard_size).min(frame_bytes.len());
        if start < frame_bytes.len() {
            pkt[HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE
                ..HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE + (end - start)]
                .copy_from_slice(&frame_bytes[start..end]);
        }
        out.push(pkt);
    }

    // Parity shards using Cauchy matrix E[i][j] = inv((K + i) ^ j)
    let hdr_offset = HEADER_SIZE + VIDEO_SHARD_SUBHEADER_SIZE;
    for i in 0..m {
        let mut pkt = vec![0u8; hdr_offset + shard_size];
        let hdr = PacketHeader {
            msg_type: MsgType::VideoShard,
            flags: base_flags | flags::PARITY_SHARD,
            seq: frame_id,
            timestamp_us,
        };
        let _ = hdr.write_to(&mut pkt);
        let sh = VideoShardHeader {
            shard_idx: (k + i) as u16,
            data_shards: k as u16,
            parity_shards: m as u16,
            total_frame_len: frame_bytes.len() as u32,
        };
        let _ = sh.write_to(&mut pkt[HEADER_SIZE..]);

        let parity_payload = &mut pkt[hdr_offset..];
        for j in 0..k {
            let coeff = gf_inv(((k + i) ^ j) as u8);
            let data_payload = &out[j][hdr_offset..];
            xor_mul_slice(parity_payload, coeff, data_payload);
        }
        out.push(pkt);
    }

    Ok(out)
}

/// Reconstructs the original frame from any `K` received shards (data and/or parity).
pub fn reconstruct_frame(
    k: usize,
    m: usize,
    total_frame_len: usize,
    shards: &[Option<Vec<u8>>],
) -> Result<Vec<u8>, FecError> {
    if k == 0 || k > 1024 || shards.len() < k {
        return Err(FecError::InvalidParams { k, m });
    }
    let shard_size = total_frame_len.max(1).div_ceil(k);

    // Fast path: all K data shards are already present (supports up to K = 1024).
    if (0..k).all(|j| shards[j].is_some()) {
        let mut out = Vec::with_capacity(total_frame_len);
        for j in 0..k {
            out.extend_from_slice(shards[j].as_ref().unwrap());
        }
        out.truncate(total_frame_len);
        return Ok(out);
    }

    if k > 220 || k + m > 255 {
        return Err(FecError::InvalidParams { k, m });
    }

    // Collect exactly K available rows (preferring original data shards first).
    let mut selected_indices = Vec::with_capacity(k);
    for (idx, shard) in shards.iter().enumerate() {
        if shard.is_some() {
            selected_indices.push(idx);
            if selected_indices.len() == k {
                break;
            }
        }
    }
    if selected_indices.len() < k {
        return Err(FecError::InsufficientShards {
            have: selected_indices.len(),
            need: k,
        });
    }

    // Build K x K decoding matrix augmented with K x K identity -> Gauss-Jordan inversion.
    let mut mat = vec![vec![0u8; k]; k];
    let mut inv = vec![vec![0u8; k]; k];
    for (row, &shard_idx) in selected_indices.iter().enumerate() {
        inv[row][row] = 1;
        if shard_idx < k {
            mat[row][shard_idx] = 1;
        } else {
            let p_row = shard_idx - k;
            for j in 0..k {
                mat[row][j] = gf_inv(((k + p_row) ^ j) as u8);
            }
        }
    }

    for col in 0..k {
        let mut pivot = col;
        while pivot < k && mat[pivot][col] == 0 {
            pivot += 1;
        }
        if pivot == k {
            return Err(FecError::SingularMatrix);
        }
        if pivot != col {
            mat.swap(col, pivot);
            inv.swap(col, pivot);
        }
        let diag_inv = gf_inv(mat[col][col]);
        if diag_inv != 1 {
            for c in 0..k {
                mat[col][c] = gf_mul(mat[col][c], diag_inv);
                inv[col][c] = gf_mul(inv[col][c], diag_inv);
            }
        }
        for row in 0..k {
            if row == col {
                continue;
            }
            let factor = mat[row][col];
            if factor != 0 {
                for c in 0..k {
                    let m_val = gf_mul(factor, mat[col][c]);
                    let i_val = gf_mul(factor, inv[col][c]);
                    mat[row][c] ^= m_val;
                    inv[row][c] ^= i_val;
                }
            }
        }
    }

    let mut out = Vec::with_capacity(k * shard_size);
    for j in 0..k {
        if let Some(Some(existing)) = shards.get(j) {
            out.extend_from_slice(&existing[..shard_size]);
        } else {
            let mut recovered = vec![0u8; shard_size];
            for (row_idx, &src_idx) in selected_indices.iter().enumerate() {
                let coeff = inv[j][row_idx];
                let src = shards[src_idx].as_ref().unwrap();
                xor_mul_slice(&mut recovered, coeff, &src[..shard_size]);
            }
            out.extend_from_slice(&recovered);
        }
    }
    out.truncate(total_frame_len);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::PacketHeader;

    #[test]
    fn cauchy_cross_language_vector_matches_spec() {
        // Input: 40 bytes, K = 4, M = 2, shard_size = 10
        let input = b"UltraDisplay-FEC-Vector-0123456789ABCDEF";
        let k = 4usize;
        let m = 2usize;
        let shard_size = 10usize;

        let mut p0 = vec![0u8; shard_size];
        let mut p1 = vec![0u8; shard_size];
        for j in 0..k {
            let slice = &input[j * shard_size..(j + 1) * shard_size];
            xor_mul_slice(&mut p0, gf_inv(((k + 0) ^ j) as u8), slice);
            xor_mul_slice(&mut p1, gf_inv(((k + 1) ^ j) as u8), slice);
        }

        let hex_p0: String = p0.iter().map(|b| format!("{b:02x}")).collect();
        let hex_p1: String = p1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex_p0, "02880be4ffeddac5c299");
        assert_eq!(hex_p1, "85f1250f3ad9ec5a10fe");

        // Drop shards 0 and 2 and recover from shards 1, 3, P0, P1
        let shards = vec![
            None,
            Some(input[10..20].to_vec()),
            None,
            Some(input[30..40].to_vec()),
            Some(p0),
            Some(p1),
        ];
        let recovered = reconstruct_frame(k, m, input.len(), &shards).unwrap();
        assert_eq!(&recovered, input);
    }

    #[test]
    fn packet_encode_and_recover_under_25_percent_loss() {
        let mut frame = vec![0u8; 24_500];
        for (i, b) in frame.iter_mut().enumerate() {
            *b = ((i * 37 + 13) & 0xFF) as u8;
        }
        let packets = encode_frame_to_packets(11, 555_000, flags::IDR, &frame, 25, 2).unwrap();
        let (_, body0) = PacketHeader::parse(&packets[0]).unwrap();
        let (sh0, _) = VideoShardHeader::parse(body0).unwrap();
        let k = sh0.data_shards as usize;
        let m = sh0.parity_shards as usize;
        assert_eq!(packets.len(), k + m);

        // Drop `m` data shards cleanly (burst drop of first M shards)
        let mut received: Vec<Option<Vec<u8>>> = vec![None; k + m];
        for (idx, pkt) in packets.iter().enumerate() {
            if idx < m {
                continue;
            }
            let (_, body) = PacketHeader::parse(pkt).unwrap();
            let (sh, payload) = VideoShardHeader::parse(body).unwrap();
            received[sh.shard_idx as usize] = Some(payload.to_vec());
        }

        let recovered = reconstruct_frame(k, m, frame.len(), &received).unwrap();
        assert_eq!(recovered, frame);
    }

    #[test]
    fn encodes_large_frame_and_single_shard_cleanly() {
        let big = vec![0x5Au8; 220 * 1024];
        let pkts = encode_frame_to_packets(9, 100, flags::IDR, &big, 15, 2).unwrap();
        assert!(pkts.len() <= 255);
        let single = encode_frame_single_shard(10, 200, flags::IDR, &big);
        let (hdr, body) = PacketHeader::parse(&single).unwrap();
        assert_eq!(hdr.seq, 10);
        let (sh, payload) = VideoShardHeader::parse(body).unwrap();
        assert_eq!(sh.data_shards, 1);
        assert_eq!(sh.parity_shards, 0);
        assert_eq!(payload, big.as_slice());
    }
}
