//! What an access unit is made of, for the log.

use crate::VideoCodec;

/// The types of an access unit's NAL units; none for AV1, which has no such units.
pub fn nal_kinds(codec: VideoCodec, unit: &[u8]) -> Vec<u8> {
    let kind = |header: u8| match codec {
        VideoCodec::H264 => Some(header & 0x1f),
        VideoCodec::H265 => Some((header >> 1) & 0x3f),
        VideoCodec::Av1 => None,
    };
    let mut kinds = Vec::new();
    let mut i = 2;
    while i + 1 < unit.len() {
        match unit[i] {
            0 => i += 1,
            1 if unit[i - 1] == 0 && unit[i - 2] == 0 => {
                kinds.extend(kind(unit[i + 1]));
                i += 3;
            }
            // A start code can end here at the earliest three bytes on.
            _ => i += 3,
        }
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nal_units_are_found_whatever_their_start_code() {
        let vps = [0, 0, 0, 1, 0x40, 0x01, 0x0c];
        // Has an escaped "0 0 1" inside.
        let slice = [0, 0, 1, 0x02, 0x01, 0xd0, 0, 0, 3, 1, 0x48];
        assert_eq!(nal_kinds(VideoCodec::H265, &[&vps[..], &slice].concat()), [32, 1]);
        assert_eq!(nal_kinds(VideoCodec::H264, &[0, 0, 0, 1, 0x65, 0x88]), [5]);
        assert!(nal_kinds(VideoCodec::Av1, &vps).is_empty());
    }
}
