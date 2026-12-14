//! Google Android TV Voice over BLE (ATVV) protocol definitions (platform-agnostic).

use uuid::Uuid;

pub const ATVV_SERVICE_UUID: Uuid = Uuid::from_u128(0xab5e0001_5a21_4f05_bc7d_af01f617b664);
pub const ATVV_TX_UUID: Uuid = Uuid::from_u128(0xab5e0002_5a21_4f05_bc7d_af01f617b664);
pub const ATVV_RX_UUID: Uuid = Uuid::from_u128(0xab5e0003_5a21_4f05_bc7d_af01f617b664);
pub const ATVV_CTL_UUID: Uuid = Uuid::from_u128(0xab5e0004_5a21_4f05_bc7d_af01f617b664);

pub const BATTERY_SERVICE_UUID: Uuid = Uuid::from_u128(0x0000180f_0000_1000_8000_00805f9b34fb);
pub const BATTERY_LEVEL_UUID: Uuid = Uuid::from_u128(0x00002a19_0000_1000_8000_00805f9b34fb);

pub const CMD_GET_CAPS: u8 = 0x0A;
pub const CMD_MIC_OPEN: u8 = 0x0C;
pub const CMD_MIC_CLOSE: u8 = 0x0D;
pub const CMD_MIC_EXTEND: u8 = 0x0E;

pub const CTL_AUDIO_STOP: u8 = 0x00;
pub const CTL_AUDIO_START: u8 = 0x04;
pub const CTL_START_SEARCH: u8 = 0x08;
pub const CTL_AUDIO_SYNC: u8 = 0x0A;
pub const CTL_CAPS_RESP: u8 = 0x0B;
pub const CTL_MIC_OPEN_ERROR: u8 = 0x0C;

pub const CODEC_ADPCM_8KHZ: u16 = 0x0001;
pub const CODEC_ADPCM_16KHZ: u16 = 0x0002;

#[derive(Debug, Clone)]
pub struct AtvvCaps {
    pub version_major: u8,
    pub version_minor: u8,
    pub codecs_supported: u16,
    pub bytes_per_frame: usize,
    pub bytes_per_char: usize,
    pub raw: Vec<u8>,
}

impl AtvvCaps {
    pub fn is_v1(&self) -> bool {
        self.version_major >= 1
    }

    pub fn preferred_sample_rate(&self) -> u32 {
        if (self.codecs_supported & CODEC_ADPCM_16KHZ) != 0 {
            16_000
        } else {
            8_000
        }
    }
}

#[derive(Debug, Clone)]
pub enum AtvvControlMsg {
    CapsResp(AtvvCaps),
    StartSearch,
    AudioStart {
        reason: Option<u8>,
        codec: Option<u8>,
        stream_id: Option<u8>,
    },
    AudioStop {
        reason: Option<u8>,
    },
    AudioSync {
        frame_num: u16,
        predictor: i16,
        step_index: u8,
    },
    MicOpenError {
        error_code: Option<u16>,
    },
    Unknown(Vec<u8>),
}

/// High-level events produced by an ATVV voice transport.
#[derive(Debug, Clone)]
pub enum AtvvEvent {
    Capabilities(AtvvCaps),
    StartSearch,
    AudioStart {
        sample_rate: u32,
        stream_id: u8,
        reason: Option<u8>,
    },
    AudioFrame {
        seq_num: u16,
        samples: Vec<i16>,
    },
    AudioStop {
        reason: Option<u8>,
    },
    MicOpenError {
        error_code: Option<u16>,
    },
    UnknownControl(Vec<u8>),
}

pub fn build_get_caps_v1() -> Vec<u8> {
    vec![CMD_GET_CAPS, 0x01, 0x00, 0x00, 0x03]
}

pub fn build_mic_open(caps: Option<&AtvvCaps>) -> Vec<u8> {
    match caps {
        Some(c) if !c.is_v1() => {
            let codec = if (c.codecs_supported & CODEC_ADPCM_16KHZ) != 0 {
                CODEC_ADPCM_16KHZ
            } else {
                CODEC_ADPCM_8KHZ
            };
            let [hi, lo] = codec.to_be_bytes();
            vec![CMD_MIC_OPEN, hi, lo]
        }
        _ => vec![CMD_MIC_OPEN, 0x01],
    }
}

pub fn build_mic_close(is_v1: bool, _stream_id: u8) -> Vec<u8> {
    if is_v1 {
        // Chromecast Remote (ATVV v1.0) stops immediately on `[0x0D, 0x00]`.
        vec![CMD_MIC_CLOSE, 0x00]
    } else {
        vec![CMD_MIC_CLOSE]
    }
}

pub fn parse_control_msg(data: &[u8]) -> AtvvControlMsg {
    let Some(&opcode) = data.first() else {
        return AtvvControlMsg::Unknown(Vec::new());
    };

    match opcode {
        CTL_CAPS_RESP if data.len() >= 9 => {
            let version_major = data[1];
            let version_minor = data[2];
            let codecs_supported = u16::from_be_bytes([data[3], data[4]]);
            let bytes_per_frame = u16::from_be_bytes([data[5], data[6]]) as usize;
            let bytes_per_char = u16::from_be_bytes([data[7], data[8]]) as usize;
            AtvvControlMsg::CapsResp(AtvvCaps {
                version_major,
                version_minor,
                codecs_supported,
                bytes_per_frame: if bytes_per_frame == 0 {
                    134
                } else {
                    bytes_per_frame
                },
                bytes_per_char,
                raw: data.to_vec(),
            })
        }
        CTL_START_SEARCH => AtvvControlMsg::StartSearch,
        CTL_AUDIO_START => AtvvControlMsg::AudioStart {
            reason: data.get(1).copied(),
            codec: data.get(2).copied(),
            stream_id: data.get(3).copied(),
        },
        CTL_AUDIO_STOP => AtvvControlMsg::AudioStop {
            reason: data.get(1).copied(),
        },
        CTL_AUDIO_SYNC if data.len() >= 6 => AtvvControlMsg::AudioSync {
            frame_num: u16::from_be_bytes([data[1], data[2]]),
            predictor: i16::from_be_bytes([data[3], data[4]]),
            step_index: data[5],
        },
        CTL_MIC_OPEN_ERROR => {
            let error_code = if data.len() >= 3 {
                Some(u16::from_be_bytes([data[1], data[2]]))
            } else {
                data.get(1).map(|&b| b as u16)
            };
            AtvvControlMsg::MicOpenError { error_code }
        }
        _ => AtvvControlMsg::Unknown(data.to_vec()),
    }
}
