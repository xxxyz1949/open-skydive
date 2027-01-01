//! Binary media frames: `[1 byte kind][8 bytes float64 ts][4 bytes uint32 seq][payload]`,
//! header big endian (struct `>BdI`, 13 bytes).

pub const HEADER_BYTES: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MediaKind {
    /// Client -> brain JPEG screen frame.
    ScreenFrame = 1,
    /// Client -> brain PCM16 24 kHz mono audio.
    AudioIn = 2,
    /// Brain -> client PCM16 24 kHz mono agent voice.
    VoiceOut = 3,
}

impl MediaKind {
    pub fn from_byte(b: u8) -> Option<MediaKind> {
        match b {
            1 => Some(MediaKind::ScreenFrame),
            2 => Some(MediaKind::AudioIn),
            3 => Some(MediaKind::VoiceOut),
            _ => None,
        }
    }
}

pub fn encode(kind: MediaKind, ts: f64, seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_BYTES + payload.len());
    out.push(kind as u8);
    out.extend_from_slice(&ts.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn decode(frame: &[u8]) -> Result<(MediaKind, f64, u32, &[u8]), String> {
    if frame.len() < HEADER_BYTES {
        return Err("short media frame".into());
    }
    let kind = MediaKind::from_byte(frame[0]).ok_or("unknown media kind")?;
    let ts = f64::from_be_bytes(frame[1..9].try_into().unwrap());
    let seq = u32::from_be_bytes(frame[9..13].try_into().unwrap());
    if !ts.is_finite() || ts < 0.0 {
        return Err("invalid media timestamp".into());
    }
    Ok((kind, ts, seq, &frame[HEADER_BYTES..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_matches_python_struct_layout() {
        let f = encode(MediaKind::ScreenFrame, 0.5, 17, b"jpeg");
        // struct.pack(">BdI", 1, 0.5, 17) in Python
        assert_eq!(&f[..13], &[1, 0x3f, 0xe0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 17]);
        let (k, ts, seq, p) = decode(&f).unwrap();
        assert_eq!((k, ts, seq, p), (MediaKind::ScreenFrame, 0.5, 17, &b"jpeg"[..]));
        assert!(decode(&f[..5]).is_err());
        assert!(decode(&encode(MediaKind::VoiceOut, f64::NAN, 1, b"")).is_err());
    }

    #[test]
    fn decodes_voice_out_header_and_pcm_payload() {
        // Two PCM16 LE samples (0x1234, -2): 34 12 fe ff, kind 3 = voice_out.
        let pcm = [0x34u8, 0x12, 0xfe, 0xff];
        let f = encode(MediaKind::VoiceOut, 123.5, 0x0102_0304, &pcm);
        assert_eq!(f.len(), HEADER_BYTES + pcm.len());
        assert_eq!(f[0], 3);
        assert_eq!(&f[1..9], &123.5f64.to_be_bytes());
        assert_eq!(&f[9..13], &[1, 2, 3, 4]);
        assert_eq!(&f[13..], &pcm);
        let (kind, ts, seq, payload) = decode(&f).unwrap();
        assert_eq!(kind, MediaKind::VoiceOut);
        assert_eq!(ts, 123.5);
        assert_eq!(seq, 0x0102_0304);
        assert_eq!(payload, &pcm);
        assert!(decode(&f[..12]).is_err(), "header is 13 bytes");
        assert!(decode(&[9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    }
}
