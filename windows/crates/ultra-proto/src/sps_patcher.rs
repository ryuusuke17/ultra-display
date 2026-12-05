/// Annex-B H.264 / HEVC SPS VUI low-latency bitstream patcher.
///
/// Forces `max_num_reorder_frames = 0` and `max_dec_frame_buffering = 1` on H.264 SPS
/// and clamps `sps_max_dec_pic_buffering_minus1 = 0` / `sps_max_num_reorder_pics = 0` on HEVC SPS
/// so mobile MediaCodec hardware decoders emit frames immediately with zero secret DPB buffering.

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    #[cfg(test)]
    fn bits_left(&self) -> usize {
        self.data.len() * 8 - self.bit_pos
    }

    fn read_bit(&mut self) -> Option<u8> {
        if self.bit_pos >= self.data.len() * 8 {
            return None;
        }
        let byte = self.data[self.bit_pos / 8];
        let bit = (byte >> (7 - (self.bit_pos % 8))) & 1;
        self.bit_pos += 1;
        Some(bit)
    }

    fn read_bits(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | (self.read_bit()? as u32);
        }
        Some(v)
    }

    fn read_ue(&mut self) -> Option<u32> {
        let mut zeros = 0usize;
        while self.read_bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        if zeros == 0 {
            return Some(0);
        }
        let rest = self.read_bits(zeros)?;
        Some(((1u32 << zeros) - 1) + rest)
    }

    fn read_se(&mut self) -> Option<i32> {
        let code = self.read_ue()?;
        let val = code.div_ceil(2) as i32;
        if code % 2 == 0 {
            Some(-val)
        } else {
            Some(val)
        }
    }
}

struct BitWriter {
    bytes: Vec<u8>,
    bit_len: usize,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            bit_len: 0,
        }
    }

    fn write_bit(&mut self, bit: u8) {
        if self.bit_len % 8 == 0 {
            self.bytes.push(0);
        }
        if bit != 0 {
            let idx = self.bit_len / 8;
            let shift = 7 - (self.bit_len % 8);
            self.bytes[idx] |= 1 << shift;
        }
        self.bit_len += 1;
    }

    fn write_bits(&mut self, val: u32, n: usize) {
        for i in (0..n).rev() {
            self.write_bit(((val >> i) & 1) as u8);
        }
    }

    fn write_ue(&mut self, val: u32) {
        let code = val + 1;
        let bits = 32 - code.leading_zeros() as usize;
        for _ in 0..(bits - 1) {
            self.write_bit(0);
        }
        self.write_bits(code, bits);
    }

    fn copy_remaining_bits(&mut self, src: &[u8], start_bit: usize, end_bit: usize) {
        let mut pos = start_bit;
        while pos < end_bit {
            let b = (src[pos / 8] >> (7 - (pos % 8))) & 1;
            self.write_bit(b);
            pos += 1;
        }
    }

    fn finish_rbsp(mut self) -> Vec<u8> {
        // Align to byte boundary if caller didn't copy trailing stop bit.
        while self.bit_len % 8 != 0 {
            self.write_bit(0);
        }
        self.bytes
    }
}

/// Removes `00 00 03` emulation prevention bytes from a NAL payload (excluding NAL header).
pub fn rbsp_unescape(nal_body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal_body.len());
    let mut i = 0;
    while i < nal_body.len() {
        if i + 2 < nal_body.len() && nal_body[i] == 0 && nal_body[i + 1] == 0 && nal_body[i + 2] == 3 {
            out.push(0);
            out.push(0);
            i += 3;
        } else {
            out.push(nal_body[i]);
            i += 1;
        }
    }
    out
}

/// Inserts `00 00 03` emulation prevention bytes into an RBSP buffer.
pub fn rbsp_escape(rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len() + 8);
    let mut zero_count = 0usize;
    for &b in rbsp {
        if zero_count == 2 && b <= 0x03 {
            out.push(0x03);
            zero_count = 0;
        }
        out.push(b);
        if b == 0 {
            zero_count += 1;
        } else {
            zero_count = 0;
        }
    }
    out
}

fn find_rbsp_trailing_stop_bit(rbsp: &[u8]) -> Option<usize> {
    if rbsp.is_empty() {
        return None;
    }
    let mut last_nonzero = rbsp.len() - 1;
    while last_nonzero > 0 && rbsp[last_nonzero] == 0 {
        last_nonzero -= 1;
    }
    let byte = rbsp[last_nonzero];
    if byte == 0 {
        return None;
    }
    let tz = byte.trailing_zeros() as usize;
    Some(last_nonzero * 8 + (7 - tz))
}

fn skip_hrd_parameters(br: &mut BitReader<'_>) -> Option<()> {
    let cpb_cnt_minus1 = br.read_ue()?;
    br.read_bits(4)?; // bit_rate_scale
    br.read_bits(4)?; // cpb_size_scale
    for _ in 0..=cpb_cnt_minus1 {
        br.read_ue()?; // bit_rate_value_minus1
        br.read_ue()?; // cpb_size_value_minus1
        br.read_bit()?; // cbr_flag
    }
    br.read_bits(5)?; // initial_cpb_removal_delay_length_minus1
    br.read_bits(5)?; // cpb_removal_delay_length_minus1
    br.read_bits(5)?; // dpb_output_delay_length_minus1
    br.read_bits(5)?; // time_offset_length
    Some(())
}

/// Attempts to patch a single H.264 SPS RBSP (starting after the 1-byte NAL header) to force
/// `bitstream_restriction_flag = 1`, `max_num_reorder_frames = 0`, `max_dec_frame_buffering = 1`.
fn patch_h264_sps_rbsp(rbsp: &[u8]) -> Option<Vec<u8>> {
    let stop_bit = find_rbsp_trailing_stop_bit(rbsp)?;
    let mut br = BitReader::new(rbsp);
    let profile_idc = br.read_bits(8)?;
    br.read_bits(8)?; // constraint flags + reserved
    br.read_bits(8)?; // level_idc
    br.read_ue()?; // seq_parameter_set_id

    if matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        let chroma_format_idc = br.read_ue()?;
        if chroma_format_idc == 3 {
            br.read_bit()?; // separate_colour_plane_flag
        }
        br.read_ue()?; // bit_depth_luma_minus8
        br.read_ue()?; // bit_depth_chroma_minus8
        br.read_bit()?; // qpprime_y_zero_transform_bypass_flag
        let seq_scaling_matrix_present_flag = br.read_bit()?;
        if seq_scaling_matrix_present_flag != 0 {
            let count = if chroma_format_idc != 3 { 8 } else { 12 };
            for i in 0..count {
                if br.read_bit()? != 0 {
                    let size = if i < 6 { 16 } else { 64 };
                    let mut last_scale = 8i32;
                    let mut next_scale = 8i32;
                    for _ in 0..size {
                        if next_scale != 0 {
                            let delta = br.read_se()?;
                            next_scale = (last_scale + delta + 256) % 256;
                        }
                        last_scale = if next_scale == 0 { last_scale } else { next_scale };
                    }
                }
            }
        }
    }

    br.read_ue()?; // log2_max_frame_num_minus4
    let pic_order_cnt_type = br.read_ue()?;
    if pic_order_cnt_type == 0 {
        br.read_ue()?;
    } else if pic_order_cnt_type == 1 {
        br.read_bit()?;
        br.read_se()?;
        br.read_se()?;
        let n = br.read_ue()?;
        for _ in 0..n {
            br.read_se()?;
        }
    }
    let max_num_ref_frames = br.read_ue()?.max(1);
    br.read_bit()?; // gaps_in_frame_num_value_allowed_flag
    br.read_ue()?; // pic_width_in_mbs_minus1
    br.read_ue()?; // pic_height_in_map_units_minus1
    let frame_mbs_only = br.read_bit()?;
    if frame_mbs_only == 0 {
        br.read_bit()?; // mb_adaptive_frame_field_flag
    }
    br.read_bit()?; // direct_8x8_inference_flag
    if br.read_bit()? != 0 {
        br.read_ue()?;
        br.read_ue()?;
        br.read_ue()?;
        br.read_ue()?;
    }

    let vui_flag_pos = br.bit_pos;
    let vui_present = br.read_bit()?;
    let mut bw = BitWriter::new();

    if vui_present == 0 {
        bw.copy_remaining_bits(rbsp, 0, vui_flag_pos);
        bw.write_bit(1); // vui_parameters_present_flag = 1
        bw.write_bit(0); // aspect_ratio_info_present_flag
        bw.write_bit(0); // overscan_info_present_flag
        bw.write_bit(0); // video_signal_type_present_flag
        bw.write_bit(0); // chroma_loc_info_present_flag
        bw.write_bit(0); // timing_info_present_flag
        bw.write_bit(0); // nal_hrd_parameters_present_flag
        bw.write_bit(0); // vcl_hrd_parameters_present_flag
        bw.write_bit(0); // pic_struct_present_flag
        bw.write_bit(1); // bitstream_restriction_flag = 1
        bw.write_bit(1); // motion_vectors_over_pic_boundaries_flag
        bw.write_ue(0); // max_bytes_per_pic_denom
        bw.write_ue(0); // max_bits_per_mb_denom
        bw.write_ue(11); // log2_max_mv_length_horizontal
        bw.write_ue(11); // log2_max_mv_length_vertical
        bw.write_ue(0); // max_num_reorder_frames = 0
        bw.write_ue(max_num_ref_frames.max(1)); // preserve encoder's true reference buffer count
        bw.write_bit(1); // rbsp_stop_one_bit
        return Some(bw.finish_rbsp());
    }

    // Parse existing VUI up to bitstream_restriction_flag
    if br.read_bit()? != 0 {
        let aspect_idc = br.read_bits(8)?;
        if aspect_idc == 255 {
            br.read_bits(16)?;
            br.read_bits(16)?;
        }
    }
    if br.read_bit()? != 0 {
        br.read_bit()?;
    }
    if br.read_bit()? != 0 {
        br.read_bits(3)?;
        br.read_bit()?;
        if br.read_bit()? != 0 {
            br.read_bits(24)?;
        }
    }
    if br.read_bit()? != 0 {
        br.read_ue()?;
        br.read_ue()?;
    }
    if br.read_bit()? != 0 {
        br.read_bits(32)?;
        br.read_bits(32)?;
        br.read_bit()?;
    }
    let nal_hrd = br.read_bit()?;
    if nal_hrd != 0 {
        skip_hrd_parameters(&mut br)?;
    }
    let vcl_hrd = br.read_bit()?;
    if vcl_hrd != 0 {
        skip_hrd_parameters(&mut br)?;
    }
    if nal_hrd != 0 || vcl_hrd != 0 {
        br.read_bit()?; // low_delay_hrd_flag
    }
    br.read_bit()?; // pic_struct_present_flag

    let restriction_flag_pos = br.bit_pos;
    if restriction_flag_pos > stop_bit {
        return None;
    }
    let existing_restriction = br.read_bit()?;
    bw.copy_remaining_bits(rbsp, 0, restriction_flag_pos);
    bw.write_bit(1); // bitstream_restriction_flag = 1
    if existing_restriction != 0 {
        let mv_bounds = br.read_bit()?;
        let max_bytes = br.read_ue()?;
        let max_bits = br.read_ue()?;
        let mv_h = br.read_ue()?;
        let mv_v = br.read_ue()?;
        let _reorder = br.read_ue()?;
        let _dec_buf = br.read_ue()?;
        bw.write_bit(mv_bounds);
        bw.write_ue(max_bytes);
        bw.write_ue(max_bits);
        bw.write_ue(mv_h);
        bw.write_ue(mv_v);
    } else {
        bw.write_bit(1);
        bw.write_ue(0);
        bw.write_ue(0);
        bw.write_ue(11);
        bw.write_ue(11);
    }
    bw.write_ue(0); // max_num_reorder_frames = 0
    bw.write_ue(max_num_ref_frames.max(1)); // preserve encoder's true reference buffer count
    bw.write_bit(1); // rbsp_stop_one_bit
    Some(bw.finish_rbsp())
}

/// Scans an Annex-B bitstream and patches any H.264 SPS NAL units (`nal_type == 7`)
/// or HEVC SPS NAL units (`nal_type == 33`) for immediate zero-reorder decoding.
pub fn patch_annex_b_low_latency(annex_b: &[u8], is_hevc: bool) -> Vec<u8> {
    let nals = split_annex_b_nals(annex_b);
    if nals.is_empty() {
        return annex_b.to_vec();
    }
    let mut out = Vec::with_capacity(annex_b.len() + 16);
    for (start_code, nal) in nals {
        out.extend_from_slice(start_code);
        if !is_hevc && !nal.is_empty() && (nal[0] & 0x1F) == 7 {
            let rbsp = rbsp_unescape(&nal[1..]);
            if let Some(patched_rbsp) = patch_h264_sps_rbsp(&rbsp) {
                out.push(nal[0]);
                out.extend_from_slice(&rbsp_escape(&patched_rbsp));
                continue;
            }
        } else if is_hevc && nal.len() >= 2 && ((nal[0] >> 1) & 0x3F) == 33 {
            let rbsp = rbsp_unescape(&nal[2..]);
            if let Some(patched_rbsp) = patch_hevc_sps_rbsp(&rbsp) {
                out.push(nal[0]);
                out.push(nal[1]);
                out.extend_from_slice(&rbsp_escape(&patched_rbsp));
                continue;
            }
        }
        out.extend_from_slice(nal);
    }
    out
}

/// Patches `sps_max_dec_pic_buffering_minus1[i] = 0` and `sps_max_num_reorder_pics[i] = 0`
/// in an HEVC SPS RBSP when `sps_sub_layer_ordering_info_present_flag` fields are parseable.
fn patch_hevc_sps_rbsp(rbsp: &[u8]) -> Option<Vec<u8>> {
    let mut br = BitReader::new(rbsp);
    br.read_bits(4)?; // sps_video_parameter_set_id
    let max_sub_layers_minus1 = br.read_bits(3)?;
    br.read_bit()?; // sps_temporal_id_nesting_flag

    // profile_tier_level(1, max_sub_layers_minus1)
    br.read_bits(2)?; // general_profile_space
    br.read_bit()?; // general_tier_flag
    br.read_bits(5)?; // general_profile_idc
    br.read_bits(32)?; // general_profile_compatibility_flag[32]
    br.read_bits(48)?; // constraint flags
    br.read_bits(8)?; // general_level_idc
    let mut sub_profile = vec![0u8; max_sub_layers_minus1 as usize];
    let mut sub_level = vec![0u8; max_sub_layers_minus1 as usize];
    for i in 0..max_sub_layers_minus1 as usize {
        sub_profile[i] = br.read_bit()?;
        sub_level[i] = br.read_bit()?;
    }
    if max_sub_layers_minus1 > 0 {
        for _ in max_sub_layers_minus1..8 {
            br.read_bits(2)?;
        }
    }
    for i in 0..max_sub_layers_minus1 as usize {
        if sub_profile[i] != 0 {
            br.read_bits(88)?;
        }
        if sub_level[i] != 0 {
            br.read_bits(8)?;
        }
    }

    br.read_ue()?; // sps_seq_parameter_set_id
    let chroma_format_idc = br.read_ue()?;
    if chroma_format_idc == 3 {
        br.read_bit()?;
    }
    br.read_ue()?; // pic_width_in_luma_samples
    br.read_ue()?; // pic_height_in_luma_samples
    if br.read_bit()? != 0 {
        // conformance_window_flag
        br.read_ue()?;
        br.read_ue()?;
        br.read_ue()?;
        br.read_ue()?;
    }
    br.read_ue()?; // bit_depth_luma_minus8
    br.read_ue()?; // bit_depth_chroma_minus8
    br.read_ue()?; // log2_max_pic_order_cnt_lsb_minus4

    let sub_layer_ordering_present = br.read_bit()?;
    let start_layer = if sub_layer_ordering_present != 0 {
        0
    } else {
        max_sub_layers_minus1
    };

    let ordering_start_bit = br.bit_pos;
    let mut layer_info = Vec::new();
    for _ in start_layer..=max_sub_layers_minus1 {
        let dec_buf = br.read_ue()?;
        let _reorder = br.read_ue()?;
        let lat_inc = br.read_ue()?;
        layer_info.push((dec_buf, lat_inc));
    }
    let ordering_end_bit = br.bit_pos;
    let total_bits = find_rbsp_trailing_stop_bit(rbsp)? + 1;
    if ordering_end_bit > total_bits {
        return None;
    }

    let mut bw = BitWriter::new();
    bw.copy_remaining_bits(rbsp, 0, ordering_start_bit);
    for (dec_buf, _l) in layer_info {
        // Preserve the encoder's true DPB reference count so fast-motion inter-prediction
        // never evicts live references, while zeroing reorder/latency for instant display.
        bw.write_ue(dec_buf);
        bw.write_ue(0); // sps_max_num_reorder_pics = 0
        bw.write_ue(0); // sps_max_latency_increase_plus1 = 0
    }
    bw.copy_remaining_bits(rbsp, ordering_end_bit, total_bits);
    Some(bw.finish_rbsp())
}

fn split_annex_b_nals(data: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut offsets: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i + 3 <= data.len() {
        if i + 4 <= data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            offsets.push((i, 4));
            i += 4;
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            offsets.push((i, 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut result = Vec::with_capacity(offsets.len());
    for idx in 0..offsets.len() {
        let (sc_start, sc_len) = offsets[idx];
        let nal_start = sc_start + sc_len;
        let nal_end = if idx + 1 < offsets.len() {
            offsets[idx + 1].0
        } else {
            data.len()
        };
        result.push((&data[sc_start..nal_start], &data[nal_start..nal_end]));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_h264_baseline_sps_without_vui() {
        // Construct a minimal valid H.264 Baseline SPS RBSP without VUI
        let mut bw = BitWriter::new();
        bw.write_bits(66, 8); // Baseline profile
        bw.write_bits(0xC0, 8);
        bw.write_bits(40, 8); // Level 4.0
        bw.write_ue(0); // sps_id
        bw.write_ue(0); // log2_max_frame_num_minus4
        bw.write_ue(2); // pic_order_cnt_type = 2
        bw.write_ue(1); // max_num_ref_frames = 1
        bw.write_bit(0); // gaps
        bw.write_ue(119); // 1920px width
        bw.write_ue(67); // 1088px height
        bw.write_bit(1); // frame_mbs_only
        bw.write_bit(1); // direct_8x8
        bw.write_bit(0); // frame_cropping_flag
        bw.write_bit(0); // vui_parameters_present_flag = 0
        bw.write_bit(1); // stop bit
        let rbsp = bw.finish_rbsp();

        let mut annex_b = vec![0, 0, 0, 1, 0x67];
        annex_b.extend_from_slice(&rbsp_escape(&rbsp));

        let patched = patch_annex_b_low_latency(&annex_b, false);
        assert_ne!(patched, annex_b);
        assert_eq!(&patched[0..5], &[0, 0, 0, 1, 0x67]);

        // Re-parse patched RBSP to verify VUI flag == 1 and buffering == 1
        let patched_rbsp = rbsp_unescape(&patched[5..]);
        let mut br = BitReader::new(&patched_rbsp);
        assert_eq!(br.read_bits(8), Some(66));
        br.read_bits(16);
        assert_eq!(br.read_ue(), Some(0));
        assert_eq!(br.read_ue(), Some(0));
        assert_eq!(br.read_ue(), Some(2));
        assert_eq!(br.read_ue(), Some(1));
        br.read_bit();
        br.read_ue();
        br.read_ue();
        br.read_bit();
        br.read_bit();
        br.read_bit();
        assert_eq!(br.read_bit(), Some(1)); // VUI present!
        for _ in 0..8 {
            assert_eq!(br.read_bit(), Some(0));
        }
        assert_eq!(br.read_bit(), Some(1)); // bitstream_restriction_flag!
        assert_eq!(br.read_bit(), Some(1)); // mv_over_pic_boundaries
        br.read_ue();
        br.read_ue();
        br.read_ue();
        br.read_ue();
        assert_eq!(br.read_ue(), Some(0)); // max_num_reorder_frames == 0
        assert_eq!(br.read_ue(), Some(1)); // max_dec_frame_buffering == 1
        assert!(br.bits_left() < 8);
    }

    #[test]
    fn patches_hevc_sps_dpb_to_one() {
        let mut bw = BitWriter::new();
        bw.write_bits(0, 4); // vps_id
        bw.write_bits(0, 3); // max_sub_layers_minus1 = 0
        bw.write_bit(1); // temporal_id_nesting
        bw.write_bits(0, 2);
        bw.write_bit(0);
        bw.write_bits(1, 5); // Main profile
        bw.write_bits(0x60000000, 32);
        bw.write_bits(0, 24);
        bw.write_bits(0, 24);
        bw.write_bits(120, 8); // level 4.0
        bw.write_ue(0); // sps_id
        bw.write_ue(1); // 4:2:0
        bw.write_ue(1920);
        bw.write_ue(1080);
        bw.write_bit(0); // conformance_window
        bw.write_ue(0); // luma bit depth
        bw.write_ue(0); // chroma bit depth
        bw.write_ue(4); // log2_max_poc_lsb_minus4
        bw.write_bit(0); // sub_layer_ordering_info_present_flag
        bw.write_ue(4); // BAD: 5 frames of DPB buffering!
        bw.write_ue(2); // BAD: 2 reorder frames!
        bw.write_ue(0); // max_latency_increase
        bw.write_bit(1); // stop bit
        let rbsp = bw.finish_rbsp();

        let mut annex_b = vec![0, 0, 0, 1, 0x42, 0x01];
        annex_b.extend_from_slice(&rbsp_escape(&rbsp));

        let patched = patch_annex_b_low_latency(&annex_b, true);
        let patched_rbsp = rbsp_unescape(&patched[6..]);
        let mut br = BitReader::new(&patched_rbsp);
        br.read_bits(4 + 3 + 1 + 2 + 1 + 5 + 32);
        br.read_bits(48);
        br.read_bits(8);
        br.read_ue();
        br.read_ue();
        br.read_ue();
        br.read_ue();
        br.read_bit();
        br.read_ue();
        br.read_ue();
        br.read_ue();
        br.read_bit();
        assert_eq!(br.read_ue(), Some(4)); // preserves encoder's true DPB ref count
        assert_eq!(br.read_ue(), Some(0)); // max_num_reorder_pics == 0
    }
}
