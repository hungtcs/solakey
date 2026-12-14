//! IMA-ADPCM decoder for Google ATVV audio streams (platform-agnostic).

const INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub seq_num: u16,
    pub frame_id: u8,
    pub samples: Vec<i16>,
}

#[derive(Debug, Default, Clone)]
pub struct ImaAdpcmDecoder {
    predictor: i32,
    step_index: usize,
}

impl ImaAdpcmDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self, predictor: i16, step_index: u8) {
        self.predictor = predictor as i32;
        self.step_index = (step_index as usize).min(STEP_TABLE.len() - 1);
    }

    #[inline]
    fn decode_nibble(&mut self, nibble: u8) -> i16 {
        let step = STEP_TABLE[self.step_index];
        let mut diff = step >> 3;
        if (nibble & 1) != 0 {
            diff += step >> 2;
        }
        if (nibble & 2) != 0 {
            diff += step >> 1;
        }
        if (nibble & 4) != 0 {
            diff += step;
        }
        if (nibble & 8) != 0 {
            self.predictor -= diff;
        } else {
            self.predictor += diff;
        }
        self.predictor = self.predictor.clamp(i16::MIN as i32, i16::MAX as i32);

        let next_idx = (self.step_index as i32 + INDEX_TABLE[(nibble & 0x0f) as usize])
            .clamp(0, (STEP_TABLE.len() - 1) as i32);
        self.step_index = next_idx as usize;

        self.predictor as i16
    }

    /// Decode an ATVV v0.4 framed packet (6-byte BE header + ADPCM payload).
    pub fn decode_atvv_frame(&mut self, frame: &[u8]) -> Option<DecodedFrame> {
        if frame.len() < 6 {
            return None;
        }
        let seq_num = u16::from_be_bytes([frame[0], frame[1]]);
        let frame_id = frame[2];
        let prev_sample = i16::from_be_bytes([frame[3], frame[4]]);
        let step_index = frame[5];

        self.reset(prev_sample, step_index);

        let payload = &frame[6..];
        let mut samples = Vec::with_capacity(payload.len() * 2);
        for &byte in payload {
            samples.push(self.decode_nibble((byte >> 4) & 0x0f));
            samples.push(self.decode_nibble(byte & 0x0f));
        }

        Some(DecodedFrame {
            seq_num,
            frame_id,
            samples,
        })
    }

    /// Decode a headerless continuous IMA-ADPCM stream chunk (ATVV v1.0).
    pub fn decode_raw_stream(&mut self, data: &[u8]) -> Vec<i16> {
        let mut samples = Vec::with_capacity(data.len() * 2);
        for &byte in data {
            samples.push(self.decode_nibble((byte >> 4) & 0x0f));
            samples.push(self.decode_nibble(byte & 0x0f));
        }
        samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_empty_or_short_frame_returns_none() {
        let mut dec = ImaAdpcmDecoder::new();
        assert!(dec.decode_atvv_frame(&[0, 1, 2]).is_none());
    }

    #[test]
    fn decode_standard_134_byte_frame_produces_256_samples() {
        let mut dec = ImaAdpcmDecoder::new();
        let mut frame = vec![0u8; 134];
        frame[1] = 0x05;
        frame[5] = 10;
        let decoded = dec.decode_atvv_frame(&frame).unwrap();
        assert_eq!(decoded.seq_num, 5);
        assert_eq!(decoded.samples.len(), 256);
    }

    #[test]
    fn decode_v1_240_byte_chunk_produces_480_samples() {
        let mut dec = ImaAdpcmDecoder::new();
        let samples = dec.decode_raw_stream(&vec![0x08u8; 240]);
        assert_eq!(samples.len(), 480);
    }
}
