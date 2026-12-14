//! Fan-out audio pipeline: routes decoded PCM to the virtual mic sink and
//! any pluggable downstream `AudioConsumer`s (e.g. future ASR / voice input).

use std::sync::Arc;

use crate::domain::AudioLevel;
use crate::traits::{AudioConsumer, VirtualMicSink};

pub struct AudioPipeline {
    virtual_mic: Arc<dyn VirtualMicSink>,
    consumers: Vec<Arc<dyn AudioConsumer>>,
}

impl AudioPipeline {
    pub fn new(virtual_mic: Arc<dyn VirtualMicSink>) -> Self {
        Self {
            virtual_mic,
            consumers: Vec::new(),
        }
    }

    /// Attach a downstream audio consumer (e.g. ASR engine or WAV recorder).
    pub fn add_consumer(&mut self, consumer: Arc<dyn AudioConsumer>) {
        self.consumers.push(consumer);
    }

    pub fn on_stream_start(&self, sample_rate: u32) {
        self.virtual_mic.set_active(true);
        for c in &self.consumers {
            c.on_stream_start(sample_rate);
        }
    }

    /// Feed a decoded PCM frame into the virtual mic and all consumers, returning its audio level.
    pub fn on_audio_frame(&self, samples: &[i16]) -> AudioLevel {
        self.virtual_mic.push_pcm(samples);
        for c in &self.consumers {
            c.on_audio_frame(samples);
        }
        compute_level(samples)
    }

    pub fn on_stream_stop(&self) {
        self.virtual_mic.set_active(false);
        for c in &self.consumers {
            c.on_stream_stop();
        }
    }
}

pub fn compute_level(samples: &[i16]) -> AudioLevel {
    if samples.is_empty() {
        return AudioLevel::default();
    }
    let mut peak: u16 = 0;
    let mut sum_sq: f64 = 0.0;
    for &s in samples {
        let abs = s.unsigned_abs();
        if abs > peak {
            peak = abs;
        }
        let f = s as f64 / 32768.0;
        sum_sq += f * f;
    }
    AudioLevel {
        peak: (peak as f32 / 32768.0).clamp(0.0, 1.0),
        rms: (sum_sq / samples.len() as f64).sqrt().clamp(0.0, 1.0) as f32,
    }
}
