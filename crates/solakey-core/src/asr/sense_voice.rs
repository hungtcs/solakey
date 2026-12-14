//! Local offline SenseVoice-Small speech recognizer powered by `sherpa-onnx`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig};
use tracing::info;

use crate::traits::SpeechRecognizer;

pub struct SenseVoiceRecognizer {
    recognizer: Mutex<OfflineRecognizer>,
}

impl SenseVoiceRecognizer {
    /// Load SenseVoice ONNX model (`model.int8.onnx` or `model.onnx`) and `tokens.txt` from `model_dir`.
    pub fn load(model_dir: &Path, language: &str, num_threads: usize) -> Result<Self> {
        let model_path = if model_dir.join("model.int8.onnx").exists() {
            model_dir.join("model.int8.onnx")
        } else if model_dir.join("model.onnx").exists() {
            model_dir.join("model.onnx")
        } else {
            return Err(anyhow!(
                "no SenseVoice ONNX model found in {} (expected model.int8.onnx or model.onnx)",
                model_dir.display()
            ));
        };

        let tokens_path = model_dir.join("tokens.txt");
        if !tokens_path.exists() {
            return Err(anyhow!(
                "tokens.txt not found in {}",
                model_dir.display()
            ));
        }

        let mut cfg = OfflineRecognizerConfig::default();
        cfg.model_config.sense_voice = OfflineSenseVoiceModelConfig {
            model: Some(model_path.to_string_lossy().into_owned()),
            language: Some(language.to_string()),
            use_itn: true,
        };
        cfg.model_config.tokens = Some(tokens_path.to_string_lossy().into_owned());
        cfg.model_config.num_threads = num_threads.clamp(1, 16) as i32;

        let t0 = Instant::now();
        let recognizer = OfflineRecognizer::create(&cfg).ok_or_else(|| {
            anyhow!(
                "failed to initialize sherpa-onnx SenseVoice recognizer from {}",
                model_dir.display()
            )
        })?;
        info!(
            "Loaded local SenseVoice model ({}) in {}ms",
            model_path.display(),
            t0.elapsed().as_millis()
        );

        Ok(Self {
            recognizer: Mutex::new(recognizer),
        })
    }

    /// Default directory where downloaded local models are stored (`~/.local/share/solakey/models`).
    pub fn default_models_root() -> Option<PathBuf> {
        dirs::data_local_dir().map(|d| d.join("solakey").join("models"))
    }

    /// Auto-discover an installed SenseVoice model directory under `~/.local/share/solakey/models/`.
    pub fn discover_default_model_dir() -> Option<PathBuf> {
        let models_root = Self::default_models_root()?;
        let entries = std::fs::read_dir(&models_root).ok()?;
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir()
                && (p.join("model.int8.onnx").exists() || p.join("model.onnx").exists())
                && p.join("tokens.txt").exists()
            {
                return Some(p);
            }
        }
        None
    }
}

impl SpeechRecognizer for SenseVoiceRecognizer {
    fn transcribe(&self, sample_rate: u32, pcm_i16: &[i16]) -> Result<String> {
        if pcm_i16.is_empty() {
            return Ok(String::new());
        }

        let samples_f32: Vec<f32> = pcm_i16.iter().map(|&s| s as f32 / 32768.0).collect();
        let t0 = Instant::now();
        let raw_text = {
            let rec = self
                .recognizer
                .lock()
                .map_err(|_| anyhow!("recognizer mutex poisoned"))?;
            let stream = rec.create_stream();
            stream.accept_waveform(sample_rate as i32, &samples_f32);
            rec.decode(&stream);
            stream
                .get_result()
                .map(|r| r.text)
                .context("sherpa-onnx returned empty result")?
        };

        let cleaned = raw_text.trim().to_string();
        let audio_secs = pcm_i16.len() as f64 / sample_rate as f64;
        info!(
            "SenseVoice transcribed {:.2}s audio in {}ms -> {:?}",
            audio_secs,
            t0.elapsed().as_millis(),
            cleaned
        );
        Ok(cleaned)
    }
}
