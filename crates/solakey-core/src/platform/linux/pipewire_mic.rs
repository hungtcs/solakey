//! Linux PipeWire virtual microphone (`Audio/Source`) implementing `VirtualMicSink`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use anyhow::{Result, anyhow};
use pipewire as pw;
use pw::properties::properties;
use pw::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pw::spa::pod::Pod;
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Producer, Split};
use tracing::{error, info};

use crate::traits::VirtualMicSink;

/// Exposes decoded remote PCM as a persistent PipeWire `Audio/Source` node.
/// Outputs silence when idle and live 16-bit mono PCM when the remote mic is active.
pub struct PipeWireVirtualMic {
    name: String,
    sample_rate: u32,
    active: AtomicBool,
    producer: Mutex<ringbuf::HeapProd<i16>>,
    quit_tx: pw::channel::Sender<()>,
    _thread: Option<thread::JoinHandle<()>>,
}

impl PipeWireVirtualMic {
    pub fn start(name: impl Into<String>, sample_rate: u32) -> Result<Self> {
        let name = name.into();
        // ~1 second lock-free PCM ring buffer
        let rb = HeapRb::<i16>::new(sample_rate as usize);
        let (producer, mut consumer) = rb.split();

        let (quit_tx, quit_rx) = pw::channel::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();

        let node_desc = name.clone();
        let thread_handle = thread::Builder::new()
            .name("solakey-pipewire".into())
            .spawn(move || {
                if let Err(e) = run_pipewire_loop(
                    &node_desc,
                    sample_rate,
                    &mut consumer,
                    quit_rx,
                    ready_tx,
                ) {
                    error!("PipeWire virtual mic loop exited with error: {e}");
                }
            })?;

        ready_rx
            .recv()
            .map_err(|_| anyhow!("PipeWire thread exited before signaling readiness"))??;

        info!(
            "PipeWire virtual microphone '{}' ready ({}Hz mono S16LE)",
            name, sample_rate
        );

        Ok(Self {
            name,
            sample_rate,
            active: AtomicBool::new(false),
            producer: Mutex::new(producer),
            quit_tx,
            _thread: Some(thread_handle),
        })
    }
}

impl VirtualMicSink for PipeWireVirtualMic {
    fn name(&self) -> &str {
        &self.name
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
    }

    fn push_pcm(&self, samples: &[i16]) {
        if let Ok(mut prod) = self.producer.lock() {
            let _ = prod.push_slice(samples);
        }
    }
}

impl Drop for PipeWireVirtualMic {
    fn drop(&mut self) {
        let _ = self.quit_tx.send(());
        if let Some(handle) = self._thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_pipewire_loop(
    node_desc: &str,
    sample_rate: u32,
    consumer: &mut ringbuf::HeapCons<i16>,
    quit_rx: pw::channel::Receiver<()>,
    ready_tx: std::sync::mpsc::Sender<Result<()>>,
) -> Result<()> {
    pw::init();

    let mainloop = match pw::main_loop::MainLoopRc::new(None) {
        Ok(m) => m,
        Err(e) => {
            let err = anyhow!("failed to create PipeWire MainLoop: {e}");
            let _ = ready_tx.send(Err(anyhow!("{err}")));
            return Err(err);
        }
    };
    let context = pw::context::ContextRc::new(&mainloop, None)
        .map_err(|e| anyhow!("failed to create PipeWire Context: {e}"))?;
    let core = match context.connect_rc(None) {
        Ok(c) => c,
        Err(e) => {
            let err = anyhow!("failed to connect to PipeWire daemon: {e}");
            let _ = ready_tx.send(Err(anyhow!("{err}")));
            return Err(err);
        }
    };

    let weak_loop = mainloop.downgrade();
    let _quit_attach = quit_rx.attach(mainloop.loop_(), move |_| {
        if let Some(ml) = weak_loop.upgrade() {
            ml.quit();
        }
    });

    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Communication",
        *pw::keys::MEDIA_CLASS => "Audio/Source",
        *pw::keys::NODE_NAME => "solakey-remote-mic",
        *pw::keys::NODE_DESCRIPTION => node_desc,
        *pw::keys::AUDIO_CHANNELS => "1",
        "audio.position" => "[ MONO ]",
    };

    let stream = pw::stream::StreamBox::new(&core, node_desc, props)
        .map_err(|e| anyhow!("failed to create PipeWire stream: {e}"))?;

    // Move consumer into a raw-safe wrapper owned by the PipeWire process callback on this thread.
    // Since MainLoop runs on this single thread, we transfer ownership of consumer via Option.
    let consumer_ptr = consumer as *mut ringbuf::HeapCons<i16>;
    // SAFETY: `consumer` lives on the stack of `run_pipewire_loop` until after `mainloop.run()` returns,
    // and `_listener` is dropped before `run_pipewire_loop` returns.
    let _listener = stream
        .add_local_listener()
        .process(move |stream, _: &mut ()| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let datas = buffer.datas_mut();
            if datas.is_empty() {
                return;
            }
            let data = &mut datas[0];
            let Some(slice) = data.data() else {
                return;
            };

            // Produce 20ms chunks (320 samples @ 16kHz), clamped to the buffer capacity.
            let max_samples = slice.len() / std::mem::size_of::<i16>();
            let n_samples = ((sample_rate / 50) as usize).max(160).min(max_samples);

            let cons = unsafe { &mut *consumer_ptr };
            let mut tmp = [0i16; 1024];
            let mut offset = 0usize;
            while offset < n_samples {
                let chunk_len = (n_samples - offset).min(tmp.len());
                let read = cons.pop_slice(&mut tmp[..chunk_len]);
                for sample in &mut tmp[read..chunk_len] {
                    *sample = 0;
                }
                for (i, &s) in tmp[..chunk_len].iter().enumerate() {
                    let bytes = s.to_le_bytes();
                    let byte_idx = (offset + i) * 2;
                    slice[byte_idx] = bytes[0];
                    slice[byte_idx + 1] = bytes[1];
                }
                offset += chunk_len;
            }

            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = std::mem::size_of::<i16>() as i32;
            *chunk.size_mut() = (n_samples * std::mem::size_of::<i16>()) as u32;
        })
        .register()
        .map_err(|e| anyhow!("failed to register PipeWire stream listener: {e}"))?;

    let mut audio_info = AudioInfoRaw::new();
    audio_info.set_format(AudioFormat::S16LE);
    audio_info.set_rate(sample_rate);
    audio_info.set_channels(1);

    let obj = pw::spa::pod::Object {
        type_: pw::spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: pw::spa::param::ParamType::EnumFormat.as_raw(),
        properties: audio_info.into(),
    };
    let values: Vec<u8> = pw::spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &pw::spa::pod::Value::Object(obj),
    )
    .map_err(|e| anyhow!("failed to serialize PipeWire audio format pod: {e:?}"))?
    .0
    .into_inner();

    let mut params = [Pod::from_bytes(&values).ok_or_else(|| anyhow!("invalid SPA pod"))?];

    stream
        .connect(
            pw::spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::AUTOCONNECT
                | pw::stream::StreamFlags::MAP_BUFFERS
                | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|e| anyhow!("failed to connect PipeWire stream: {e}"))?;

    let _ = ready_tx.send(Ok(()));
    mainloop.run();

    drop(_listener);
    drop(stream);
    Ok(())
}
