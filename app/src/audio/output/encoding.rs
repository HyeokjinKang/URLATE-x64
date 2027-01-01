//! How a device wants its samples.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    I16,
    I24,
    I32,
    /// This many bits at the low end of 32
    Low(u32),
    F32,
    F64,
}

impl Encoding {
    /// Bytes of a sample
    pub fn size(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::Low(_) | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// Write a sample to `out`, which is as long as `size`.
    pub fn write(self, sample: f32, out: &mut [u8]) {
        let whole = |bits: u32| {
            let limit = f64::from(1u32 << (bits - 1));
            (f64::from(sample) * limit).round().clamp(-limit, limit - 1.0) as i32
        };
        match self {
            Self::I16 => out.copy_from_slice(&whole(16).to_le_bytes()[..2]),
            Self::I24 => out.copy_from_slice(&whole(24).to_le_bytes()[..3]),
            Self::I32 => out.copy_from_slice(&whole(32).to_le_bytes()),
            Self::Low(bits) => out.copy_from_slice(&whole(bits).to_le_bytes()),
            Self::F32 => out.copy_from_slice(&sample.to_le_bytes()),
            Self::F64 => out.copy_from_slice(&f64::from(sample).to_le_bytes()),
        }
    }
}

/// Sample of a stereo frame for one of the channels of a device.
pub fn sample_for(frame: [f32; 2], channel: usize, channels: usize) -> f32 {
    if channels == 1 { (frame[0] + frame[1]) * 0.5 } else { frame.get(channel).copied().unwrap_or(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(encoding: Encoding, sample: f32) -> Vec<u8> {
        let mut out = vec![0; encoding.size()];
        encoding.write(sample, &mut out);
        out
    }

    #[test]
    fn writes_every_encoding() {
        assert_eq!(bytes(Encoding::I16, 0.5), [0x00, 0x40]);
        assert_eq!(bytes(Encoding::I24, -0.5), [0x00, 0x00, 0xC0]);
        assert_eq!(bytes(Encoding::I32, 0.5), [0x00, 0x00, 0x00, 0x40]);
        assert_eq!(bytes(Encoding::Low(24), -0.5), [0x00, 0x00, 0xC0, 0xFF]);
        assert_eq!(bytes(Encoding::F32, 1.5), 1.5f32.to_le_bytes());
        assert_eq!(bytes(Encoding::F64, 0.25), 0.25f64.to_le_bytes());
    }

    #[test]
    fn stays_within_whole_numbers() {
        assert_eq!(bytes(Encoding::I16, 2.0), i16::MAX.to_le_bytes());
        assert_eq!(bytes(Encoding::I16, -2.0), i16::MIN.to_le_bytes());
        assert_eq!(bytes(Encoding::I32, 1.0), i32::MAX.to_le_bytes());
        assert_eq!(bytes(Encoding::I32, -1.0), i32::MIN.to_le_bytes());
    }

    #[test]
    fn spreads_stereo_over_the_channels() {
        let heard = |channels| (0..channels).map(|i| sample_for([0.5, 1.0], i, channels)).collect::<Vec<_>>();
        assert_eq!(heard(1), [0.75]);
        assert_eq!(heard(2), [0.5, 1.0]);
        assert_eq!(heard(4), [0.5, 1.0, 0.0, 0.0]);
    }
}
