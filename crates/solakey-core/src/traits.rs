//! Cross-platform backend traits separating core logic from OS implementations.

use anyhow::Result;

use crate::domain::KeyCombo;

/// Emits synthetic keyboard events to the OS (Linux: uinput, macOS: CGEvent).
pub trait KeyEmitter: Send + Sync {
    fn tap_combo(&self, combo: &KeyCombo) -> Result<()>;
    fn press_combo(&self, combo: &KeyCombo) -> Result<()>;
    fn release_combo(&self, combo: &KeyCombo) -> Result<()>;
}

/// Exposes decoded remote PCM audio as a virtual microphone in the OS audio graph
/// (Linux: PipeWire `Audio/Source`, macOS: CoreAudio HAL / virtual device).
pub trait VirtualMicSink: Send + Sync {
    fn name(&self) -> &str;
    fn sample_rate(&self) -> u32;
    fn set_active(&self, active: bool);
    fn push_pcm(&self, samples: &[i16]);
}

/// Pluggable downstream consumer for decoded remote speech audio.
/// Future speech-to-text (ASR) / voice input integrations implement this trait
/// and attach to `AudioPipeline` without touching BLE or remapping code.
pub trait AudioConsumer: Send + Sync {
    fn on_stream_start(&self, sample_rate: u32);
    fn on_audio_frame(&self, samples: &[i16]);
    fn on_stream_stop(&self);
}

/// Injects recognized UTF-8 text into the currently focused application using
/// native OS input method protocols (Linux GNOME: IBus, future: Fcitx5 / macOS).
pub trait TextInjector: Send + Sync {
    fn commit_text(&self, text: &str) -> Result<()>;

    /// Show live uncommitted preview text at the cursor (e.g. underlined IBus preedit).
    fn update_preedit(&self, _text: &str) -> Result<()> {
        Ok(())
    }

    /// Commit an intermediate segment during long dictation while keeping the dictation
    /// input method active for subsequent streaming preedit.
    fn commit_segment(&self, text: &str) -> Result<()> {
        self.commit_text(text)
    }

    /// Clear any active preedit preview and restore the user's normal input method.
    fn clear_preedit(&self) -> Result<()> {
        Ok(())
    }
}

/// Pluggable speech-to-text recognizer (local SenseVoice / Whisper, or future cloud APIs).
pub trait SpeechRecognizer: Send + Sync {
    fn transcribe(&self, sample_rate: u32, pcm_i16: &[i16]) -> Result<String>;
}

/// A no-op `KeyEmitter` useful for tests and dry-run modes.
#[derive(Debug, Default)]
pub struct NullKeyEmitter;

impl KeyEmitter for NullKeyEmitter {
    fn tap_combo(&self, _combo: &KeyCombo) -> Result<()> {
        Ok(())
    }
    fn press_combo(&self, _combo: &KeyCombo) -> Result<()> {
        Ok(())
    }
    fn release_combo(&self, _combo: &KeyCombo) -> Result<()> {
        Ok(())
    }
}

/// A no-op `VirtualMicSink` when virtual mic is disabled or in tests.
#[derive(Debug)]
pub struct NullVirtualMicSink {
    pub sample_rate: u32,
}

impl VirtualMicSink for NullVirtualMicSink {
    fn name(&self) -> &str {
        "Null Mic"
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn set_active(&self, _active: bool) {}
    fn push_pcm(&self, _samples: &[i16]) {}
}
