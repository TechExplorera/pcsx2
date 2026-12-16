// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Speaker layouts for the interleaved frames produced by `AudioStream`.
//!
//! The C++ sample readers (`AudioStream::SampleReaderImpl`) emit channels in
//! WAVEFORMATEXTENSIBLE order, one layout per `AudioExpansionMode`. The order
//! is fully determined by the channel count, which is what this module maps.

/// Speaker positions, independent of any audio API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    FrontLeft,
    FrontRight,
    FrontCenter,
    Lfe,
    SideLeft,
    SideRight,
    RearLeft,
    RearRight,
}

use Position::*;

/// Returns the channel order for `channels` interleaved channels, or `None`
/// when PCSX2 never produces that count.
pub fn layout_for_channels(channels: u32) -> Option<&'static [Position]> {
    Some(match channels {
        2 => &[FrontLeft, FrontRight],      // Disabled (stereo)
        3 => &[FrontLeft, FrontRight, Lfe], // StereoLFE
        4 => &[FrontLeft, FrontRight, RearLeft, RearRight], // Quadraphonic
        5 => &[FrontLeft, FrontRight, Lfe, RearLeft, RearRight], // QuadraphonicLFE
        6 => &[FrontLeft, FrontRight, FrontCenter, Lfe, RearLeft, RearRight], // 5.1
        8 => &[
            FrontLeft,
            FrontRight,
            FrontCenter,
            Lfe,
            SideLeft,
            SideRight,
            RearLeft,
            RearRight,
        ], // 7.1
        _ => return None,
    })
}

/// Number of frames for `ms` milliseconds at `sample_rate`, never zero.
pub fn frames_for_ms(sample_rate: u32, ms: u32) -> u32 {
    ((u64::from(sample_rate) * u64::from(ms)) / 1000).max(1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_counts_have_matching_lengths() {
        for ch in [2u32, 3, 4, 5, 6, 8] {
            assert_eq!(layout_for_channels(ch).unwrap().len(), ch as usize);
        }
    }

    #[test]
    fn unsupported_counts_are_rejected() {
        for ch in [0u32, 1, 7, 9, 32] {
            assert!(layout_for_channels(ch).is_none());
        }
    }

    #[test]
    fn layouts_have_no_duplicate_positions() {
        for ch in [2u32, 3, 4, 5, 6, 8] {
            let l = layout_for_channels(ch).unwrap();
            for (i, a) in l.iter().enumerate() {
                assert!(!l[i + 1..].contains(a), "duplicate {a:?} in {ch}ch");
            }
        }
    }

    #[test]
    fn surround_order_matches_cpp_sample_reader() {
        // Mirrors the READ_CHANNEL_* order used by the 5.1/7.1 readers in AudioStream.
        assert_eq!(
            layout_for_channels(6).unwrap(),
            &[FrontLeft, FrontRight, FrontCenter, Lfe, RearLeft, RearRight]
        );
        assert_eq!(layout_for_channels(5).unwrap()[2], Lfe);
    }

    #[test]
    fn frames_for_ms_rounds_down_and_clamps() {
        assert_eq!(frames_for_ms(48000, 20), 960);
        assert_eq!(frames_for_ms(44100, 10), 441);
        assert_eq!(frames_for_ms(48000, 0), 1);
    }
}
