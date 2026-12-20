//! What a stream's sequence header tells the decoder about buffering.
//!
//! LG's decoders show an H.265 frame about 50 ms after it arrives and an H.264 or AV1 one about
//! 120-130 ms after (docs/TECHNICAL-NOTES.md, "Latency"). A decoder may hold frames back when the
//! header doesn't promise that pictures never need reordering: H.264 says so in the VUI's
//! `bitstream_restriction` (`max_num_reorder_frames`, `max_dec_frame_buffering`) and allows it
//! implicitly with `pic_order_cnt_type` 2; H.265 in `sps_max_dec_pic_buffering`,
//! `sps_max_num_reorder_pics` and `sps_max_latency_increase`. Moonlight rewrites the H.264 header
//! for some decoders for this reason. This module only reads the fields, so the log shows what
//! NVIDIA's streams carry before anything is rewritten.

use std::fmt::Write as _;

/// The H.264 or H.265 sequence parameter set in an Annex B access unit, described for the log.
/// `None` when the access unit has none or it doesn't parse.
pub fn describe(h265: bool, access_unit: &[u8]) -> Option<String> {
    let nal = nal_units(access_unit).find(|nal| match h265 {
        true => nal.len() > 2 && (nal[0] >> 1) & 0x3f == 33,
        false => !nal.is_empty() && nal[0] & 0x1f == 7,
    })?;
    let rbsp = unescape(&nal[if h265 { 2 } else { 1 }..]);
    let mut bits = Bits::new(&rbsp);
    if h265 { h265_sps(&mut bits) } else { h264_sps(&mut bits) }
}

/// NAL units of an Annex B stream, without their start codes.
fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends: Vec<usize> = starts.iter().skip(1).map(|&start| start - 3).chain([data.len()]).collect();
    starts.into_iter().zip(ends).map(move |(start, end)| {
        // A four-byte start code leaves its first zero at the end of the previous unit.
        let mut end = end;
        while end > start && data[end - 1] == 0 {
            end -= 1;
        }
        &data[start..end]
    })
}

/// The payload without emulation prevention bytes (00 00 03).
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &byte in data {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    fn flag(&mut self) -> Option<bool> {
        self.bit().map(|bit| bit == 1)
    }

    fn u(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0_u32, |value, _| Some(value << 1 | self.bit()?))
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        self.at += count;
        (self.at <= self.data.len() * 8).then_some(())
    }

    /// Exp-Golomb, unsigned.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1_u32 << zeros) - 1 + self.u(zeros)?)
    }

    /// Exp-Golomb, signed.
    fn se(&mut self) -> Option<i32> {
        let code = self.ue()?;
        let magnitude = i32::try_from(code.div_ceil(2)).ok()?;
        Some(if code % 2 == 1 { magnitude } else { -magnitude })
    }
}

fn h264_scaling_list(bits: &mut Bits, size: usize) -> Option<()> {
    let (mut last, mut next) = (8_i32, 8_i32);
    for _ in 0..size {
        if next != 0 {
            next = (last + bits.se()? + 256) % 256;
        }
        last = if next == 0 { last } else { next };
    }
    Some(())
}

fn h264_hrd(bits: &mut Bits) -> Option<()> {
    let count = bits.ue()? + 1;
    bits.u(8)?;
    for _ in 0..count {
        bits.ue()?;
        bits.ue()?;
        bits.flag()?;
    }
    bits.u(20).map(|_| ())
}

fn h264_sps(bits: &mut Bits) -> Option<String> {
    let profile = bits.u(8)?;
    bits.u(8)?;
    let level = bits.u(8)?;
    bits.ue()?;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        let chroma = bits.ue()?;
        if chroma == 3 {
            bits.flag()?;
        }
        bits.ue()?;
        bits.ue()?;
        bits.flag()?;
        if bits.flag()? {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.flag()? {
                    h264_scaling_list(bits, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.ue()?;
    let poc_type = bits.ue()?;
    match poc_type {
        0 => {
            bits.ue()?;
        }
        1 => {
            bits.flag()?;
            bits.se()?;
            bits.se()?;
            for _ in 0..bits.ue()? {
                bits.se()?;
            }
        }
        _ => {}
    }
    let ref_frames = bits.ue()?;
    bits.flag()?;
    let width = (bits.ue()? + 1) * 16;
    let height_units = bits.ue()? + 1;
    let frame_only = bits.flag()?;
    if !frame_only {
        bits.flag()?;
    }
    bits.flag()?;
    if bits.flag()? {
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    let height = height_units * 16 * if frame_only { 1 } else { 2 };
    let mut text = format!("H.264 SPS profile={profile} level={level} {width}x{height} poc-type={poc_type} ref-frames={ref_frames}");
    if !bits.flag()? {
        text.push_str(" vui=none");
        return Some(text);
    }
    if bits.flag()? && bits.u(8)? == 255 {
        bits.u(32)?;
    }
    if bits.flag()? {
        bits.flag()?;
    }
    if bits.flag()? {
        bits.u(4)?;
        if bits.flag()? {
            bits.u(24)?;
        }
    }
    if bits.flag()? {
        bits.ue()?;
        bits.ue()?;
    }
    if bits.flag()? {
        bits.u(32)?;
        bits.u(32)?;
        bits.flag()?;
    }
    let nal_hrd = bits.flag()?;
    if nal_hrd {
        h264_hrd(bits)?;
    }
    let vcl_hrd = bits.flag()?;
    if vcl_hrd {
        h264_hrd(bits)?;
    }
    if nal_hrd || vcl_hrd {
        let _ = write!(text, " low-delay-hrd={}", bits.bit()?);
    }
    bits.flag()?;
    if bits.flag()? {
        bits.flag()?;
        for _ in 0..4 {
            bits.ue()?;
        }
        let reorder = bits.ue()?;
        let buffering = bits.ue()?;
        let _ = write!(text, " max-num-reorder-frames={reorder} max-dec-frame-buffering={buffering}");
    } else {
        text.push_str(" bitstream-restriction=none");
    }
    Some(text)
}

/// The bit depth of the H.265 sequence parameter set in an Annex B access unit: 10 when NVIDIA
/// streams HDR (Main 10), 8 otherwise.
pub fn h265_bit_depth(access_unit: &[u8]) -> Option<u32> {
    let nal = nal_units(access_unit).find(|nal| nal.len() > 2 && (nal[0] >> 1) & 0x3f == 33)?;
    let rbsp = unescape(&nal[2..]);
    h265_sps_head(&mut Bits::new(&rbsp)).map(|head| head.depth)
}

/// HDR10 static metadata, in the units of the H.265 SEI messages: primaries and white point in
/// 0.00002, mastering luminance in 0.0001 cd/m², content light levels in cd/m². Primaries are in
/// the SEI's order (green, blue, red), x then y each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HdrMetadata {
    pub primaries: [u16; 6],
    pub white_point: [u16; 2],
    pub max_luminance: u32,
    pub min_luminance: u32,
    pub max_content_light: u16,
    pub max_average_light: u16,
}

impl Default for HdrMetadata {
    /// BT.2020 primaries, D65 white, a 1000-nit mastering display: the usual HDR10 game stream.
    fn default() -> Self {
        Self {
            primaries: [8500, 39850, 6550, 2300, 35400, 14600],
            white_point: [15635, 16450],
            max_luminance: 1000 * 10_000,
            min_luminance: 50,
            max_content_light: 1000,
            max_average_light: 400,
        }
    }
}

/// Fills `metadata` from the mastering display (137) and content light level (144) SEI messages
/// of an H.265 access unit. Returns whether either was found.
pub fn h265_hdr_sei(access_unit: &[u8], metadata: &mut HdrMetadata) -> bool {
    let mut found = false;
    for nal in nal_units(access_unit).filter(|nal| nal.len() > 2 && (nal[0] >> 1) & 0x3f == 39) {
        let rbsp = unescape(&nal[2..]);
        let mut at = 0;
        let read_number = |at: &mut usize| {
            let mut value = 0usize;
            while *at < rbsp.len() {
                let byte = rbsp[*at];
                *at += 1;
                value += usize::from(byte);
                if byte != 0xff {
                    return Some(value);
                }
            }
            None
        };
        while at + 2 < rbsp.len() {
            let (Some(kind), Some(size)) = (read_number(&mut at), read_number(&mut at)) else { break };
            let Some(payload) = rbsp.get(at..at + size) else { break };
            let u16_at = |i: usize| u16::from_be_bytes([payload[i], payload[i + 1]]);
            let u32_at = |i: usize| u32::from_be_bytes([payload[i], payload[i + 1], payload[i + 2], payload[i + 3]]);
            match kind {
                137 if size >= 24 => {
                    for (i, value) in metadata.primaries.iter_mut().enumerate() {
                        *value = u16_at(2 * i);
                    }
                    metadata.white_point = [u16_at(12), u16_at(14)];
                    metadata.max_luminance = u32_at(16);
                    metadata.min_luminance = u32_at(20);
                    found = true;
                }
                144 if size >= 4 => {
                    metadata.max_content_light = u16_at(0);
                    metadata.max_average_light = u16_at(2);
                    found = true;
                }
                _ => {}
            }
            at += size;
        }
    }
    found
}

struct H265SpsHead {
    profile: u32,
    level: u32,
    width: u32,
    height: u32,
    depth: u32,
    sub_layers: usize,
}

/// The H.265 SPS up to its bit depth; `bits` is left just after `bit_depth_chroma_minus8`.
fn h265_sps_head(bits: &mut Bits) -> Option<H265SpsHead> {
    bits.u(4)?;
    let sub_layers = bits.u(3)? as usize;
    bits.flag()?;
    // profile_tier_level: general profile (2+1+5 bits, 32 compatibility flags, 4 flags, 44 bits).
    bits.u(3)?;
    let profile = bits.u(5)?;
    bits.skip(32 + 4 + 44)?;
    let level = bits.u(8)?;
    let mut present = Vec::with_capacity(sub_layers);
    for _ in 0..sub_layers {
        present.push((bits.flag()?, bits.flag()?));
    }
    if sub_layers > 0 {
        bits.skip(2 * (8 - sub_layers))?;
    }
    for (profile_present, level_present) in present {
        if profile_present {
            bits.skip(88)?;
        }
        if level_present {
            bits.skip(8)?;
        }
    }
    bits.ue()?;
    if bits.ue()? == 3 {
        bits.flag()?;
    }
    let width = bits.ue()?;
    let height = bits.ue()?;
    if bits.flag()? {
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    let depth = bits.ue()? + 8;
    bits.ue()?;
    Some(H265SpsHead { profile, level, width, height, depth, sub_layers })
}

fn h265_sps(bits: &mut Bits) -> Option<String> {
    let H265SpsHead { profile, level, width, height, depth, sub_layers } = h265_sps_head(bits)?;
    bits.ue()?;
    let all_layers = bits.flag()?;
    let mut text = format!("H.265 SPS profile={profile} level={level} {width}x{height} {depth}-bit");
    for layer in if all_layers { 0 } else { sub_layers }..=sub_layers {
        let buffering = bits.ue()? + 1;
        let reorder = bits.ue()?;
        let latency = bits.ue()?;
        let _ = write!(text, " [layer {layer}] max-dec-pic-buffering={buffering} max-num-reorder-pics={reorder} max-latency-increase-plus1={latency}");
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes bits for test headers.
    struct Writer(Vec<bool>);

    impl Writer {
        fn u(&mut self, count: u32, value: u32) -> &mut Self {
            for bit in (0..count).rev() {
                self.0.push(value >> bit & 1 == 1);
            }
            self
        }
        fn ue(&mut self, value: u32) -> &mut Self {
            let code = value + 1;
            let length = 32 - code.leading_zeros();
            self.u(length - 1, 0).u(length, code)
        }
        fn bytes(&self) -> Vec<u8> {
            let mut out = vec![0_u8; self.0.len().div_ceil(8)];
            for (index, &bit) in self.0.iter().enumerate() {
                if bit {
                    out[index / 8] |= 0x80 >> (index % 8);
                }
            }
            out
        }
    }

    fn annex_b(header: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 1];
        out.extend_from_slice(header);
        out.extend_from_slice(payload);
        out.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84]);
        out
    }

    #[test]
    fn h264_high_profile_with_a_bitstream_restriction() {
        let mut w = Writer(Vec::new());
        w.u(8, 100).u(8, 0).u(8, 42).ue(0); // profile, constraints, level, sps id
        w.ue(1).ue(0).ue(0).u(1, 0).u(1, 0); // 4:2:0, 8-bit, no scaling matrices
        w.ue(0).ue(2).ue(1).u(1, 0); // frame num, poc type 2, 1 ref frame, no gaps
        w.ue(119).ue(67).u(1, 1).u(1, 1).u(1, 1).ue(0).ue(0).ue(0).ue(4); // 1920x1088 cropped to 1080
        w.u(1, 1); // VUI
        w.u(1, 0).u(1, 0).u(1, 0).u(1, 0); // aspect, overscan, signal type, chroma location
        w.u(1, 1).u(32, 1).u(32, 120).u(1, 1); // timing
        w.u(1, 0).u(1, 0).u(1, 0); // no HRD, no pic struct
        w.u(1, 1).u(1, 1).ue(0).ue(0).ue(16).ue(16).ue(0).ue(1); // restriction: reorder 0, buffering 1
        w.u(1, 1); // stop bit
        let text = describe(false, &annex_b(&[0x67], &w.bytes())).unwrap();
        assert_eq!(text, "H.264 SPS profile=100 level=42 1920x1088 poc-type=2 ref-frames=1 max-num-reorder-frames=0 max-dec-frame-buffering=1");
    }

    #[test]
    fn h264_without_a_bitstream_restriction() {
        let mut w = Writer(Vec::new());
        w.u(8, 66).u(8, 0).u(8, 31).ue(0).ue(0).ue(0).ue(0).ue(4).u(1, 0); // baseline, poc type 0
        w.ue(79).ue(44).u(1, 1).u(1, 1).u(1, 0).u(1, 1); // 1280x720
        w.u(1, 0).u(1, 0).u(1, 0).u(1, 0).u(1, 0).u(1, 0).u(1, 0).u(1, 0).u(1, 0).u(1, 1);
        let text = describe(false, &annex_b(&[0x67], &w.bytes())).unwrap();
        assert_eq!(text, "H.264 SPS profile=66 level=31 1280x720 poc-type=0 ref-frames=4 bitstream-restriction=none");
    }

    #[test]
    fn h265_main10_sub_layer_ordering() {
        let mut w = Writer(Vec::new());
        w.u(4, 0).u(3, 0).u(1, 1); // vps id, one layer, nesting
        w.u(3, 0).u(5, 2).u(32, 0x2000_0000).u(4, 0b1001).u(32, 0).u(12, 0).u(8, 153); // Main 10, level 5.1
        w.ue(0).ue(1).ue(3840).ue(2160).u(1, 0).ue(2).ue(2).ue(4); // 4:2:0, 3840x2160, 10-bit
        w.u(1, 1).ue(0).ue(0).ue(0); // buffering 1, reorder 0, latency 0
        w.u(1, 1);
        let text = describe(true, &annex_b(&[0x42, 0x01], &w.bytes())).unwrap();
        assert_eq!(text, "H.265 SPS profile=2 level=153 3840x2160 10-bit [layer 0] max-dec-pic-buffering=1 max-num-reorder-pics=0 max-latency-increase-plus1=0");
        assert_eq!(h265_bit_depth(&annex_b(&[0x42, 0x01], &w.bytes())), Some(10));
    }

    #[test]
    fn emulation_prevention_bytes_are_taken_out() {
        assert_eq!(unescape(&[0, 0, 3, 1, 0, 0, 3, 0]), [0, 0, 1, 0, 0, 0]);
        assert_eq!(unescape(&[1, 3, 0, 3]), [1, 3, 0, 3]);
    }

    #[test]
    fn hdr_sei_messages_are_read() {
        // Mastering display (137, 24 bytes) then content light level (144, 4 bytes).
        let mut payload = vec![0x4e, 0x01, 137, 24];
        for value in [13250u16, 34500, 7500, 3000, 34000, 16000, 15635, 16450] {
            payload.extend(value.to_be_bytes());
        }
        payload.extend(10_000_000u32.to_be_bytes());
        payload.extend(50u32.to_be_bytes());
        payload.extend([144, 4]);
        payload.extend(1000u16.to_be_bytes());
        payload.extend(400u16.to_be_bytes());
        payload.push(0x80);
        let mut unit = vec![0, 0, 0, 1];
        unit.extend(payload);
        let mut metadata = HdrMetadata::default();
        assert!(h265_hdr_sei(&unit, &mut metadata));
        assert_eq!(metadata.primaries, [13250, 34500, 7500, 3000, 34000, 16000]);
        assert_eq!(metadata.white_point, [15635, 16450]);
        assert_eq!((metadata.max_luminance, metadata.min_luminance), (10_000_000, 50));
        assert_eq!((metadata.max_content_light, metadata.max_average_light), (1000, 400));
    }

    #[test]
    fn no_header_no_description() {
        assert_eq!(describe(false, &[0, 0, 0, 1, 0x65, 0x88]), None);
        assert_eq!(describe(true, &[]), None);
    }
}
