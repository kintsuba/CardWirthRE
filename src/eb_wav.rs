//! Eligibility checks for bounded scenario WAV cues. No audio decoding or file writes in RE.
pub(crate) const MAX_WAV: usize = 1024 * 1024;

pub(crate) fn validate(bytes: &[u8]) -> Result<(), String> {
    const INVALID: &str = "invalid or unsupported EffectBooster PCM/float WAV";
    if bytes.len() < 12
        || bytes.len() > MAX_WAV
        || &bytes[..4] != b"RIFF"
        || &bytes[8..12] != b"WAVE"
    {
        return Err(INVALID.into());
    }
    fn u16_le(b: &[u8]) -> u16 {
        u16::from_le_bytes(b[..2].try_into().unwrap())
    }
    fn u32_le(b: &[u8]) -> u32 {
        u32::from_le_bytes(b[..4].try_into().unwrap())
    }
    if u32_le(&bytes[4..]) as usize != bytes.len() - 8 {
        return Err(INVALID.into());
    }
    let mut tail = &bytes[12..];
    let mut alignment = None;
    let mut found_data = false;
    for _ in 0..64 {
        if tail.is_empty() {
            return if found_data {
                Ok(())
            } else {
                Err(INVALID.into())
            };
        }
        if tail.len() < 8 {
            break;
        }
        let length = u32_le(&tail[4..]) as usize;
        let Some(end) = length.checked_add(8).filter(|n| *n <= tail.len()) else {
            break;
        };
        let chunk = &tail[8..end];
        match &tail[..4] {
            b"fmt " => {
                if alignment.is_some() || chunk.len() < 16 {
                    break;
                }
                let (kind, ch, rate, byte_rate, block, bits) = (
                    u16_le(chunk),
                    u16_le(&chunk[2..]),
                    u32_le(&chunk[4..]),
                    u32_le(&chunk[8..]),
                    u16_le(&chunk[12..]),
                    u16_le(&chunk[14..]),
                );
                if !matches!(ch, 1 | 2)
                    || !(8_000..=192_000).contains(&rate)
                    || !matches!((kind, bits), (1, 8 | 16 | 24 | 32) | (3, 32))
                    || block != ch * bits / 8
                    || byte_rate != u32::from(block) * rate
                {
                    break;
                }
                alignment = Some(usize::from(block));
            }
            b"data" => {
                if found_data
                    || alignment.is_none_or(|block| chunk.is_empty() || chunk.len() % block != 0)
                {
                    break;
                }
                found_data = true;
            }
            _ => {}
        }
        let next = end + (length & 1);
        if next > tail.len() {
            // Some old PCM writers omit padding after the final odd-size data chunk.
            return if found_data && end == tail.len() {
                Ok(())
            } else {
                Err(INVALID.into())
            };
        }
        tail = &tail[next..];
    }
    Err(INVALID.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_wave_container() {
        let mut valid = b"RIFF\x26\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x40\x1f\x00\x00\x80\x3e\x00\x00\x02\x00\x10\x00data\x02\x00\x00\x00\x00\x00".to_vec();
        assert!(validate(&valid).is_ok());
        valid[32] = 0;
        assert!(validate(&valid).is_err());
        assert!(validate(b"OggS").is_err());
        assert!(validate(&vec![0; MAX_WAV + 1]).is_err());
    }
}
