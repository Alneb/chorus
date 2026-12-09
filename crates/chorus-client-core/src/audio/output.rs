//! Where the engine's audio goes (as in the owner's poke-audio): the default sound device
//! (cpal), a WAV file rendered in real time (checking by ear or by tool without speakers), or
//! nowhere (`Silent`: a headless box plays on, silently, instead of failing).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedReceiver;

use super::BackendEvent;
use super::decode::Spec;
use super::engine::{Engine, Renderer, engine};

/// The format of the outputs that have no device to ask.
pub const DEFAULT_SPEC: Spec = Spec { rate: 48_000, channels: 2 };

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// The system's default output device.
    #[cfg(feature = "cpal")]
    Device,
    /// Render to a 32-bit float WAV file, in real time.
    Wav(PathBuf),
    /// Play silently, in real time.
    Silent,
}

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("no audio output device")]
    NoDevice,
    #[error("audio device: {0}")]
    Device(String),
    #[error("can't write {path}: {error}")]
    Wav { path: PathBuf, error: String },
    #[error("can't start the audio output thread: {0}")]
    Thread(String),
}

/// An engine playing to `output`, and its events (give both to the player).
pub fn open(output: Output) -> Result<(Engine, UnboundedReceiver<BackendEvent>), OutputError> {
    match output {
        #[cfg(feature = "cpal")]
        Output::Device => device::open(),
        Output::Wav(path) => {
            let spec = DEFAULT_SPEC;
            let writer = hound::WavWriter::create(
                &path,
                hound::WavSpec {
                    channels: u16::try_from(spec.channels).unwrap_or(2),
                    sample_rate: spec.rate,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                },
            )
            .map_err(|e| OutputError::Wav { path: path.clone(), error: e.to_string() })?;
            clocked(spec, Some(writer))
        }
        Output::Silent => clocked(DEFAULT_SPEC, None),
    }
}

type WavWriter = hound::WavWriter<std::io::BufWriter<std::fs::File>>;

/// A thread that renders as fast as a device would play, writing to `wav` if given.
fn clocked(spec: Spec, wav: Option<WavWriter>) -> Result<(Engine, UnboundedReceiver<BackendEvent>), OutputError> {
    let (mut engine, renderer, events) = engine(spec);
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::Builder::new()
        .name("chorus-audio-clock".into())
        .spawn({
            let stop = stop.clone();
            move || run_clocked(renderer, wav, &stop)
        })
        .map_err(|e| OutputError::Thread(e.to_string()))?;
    engine.hold_output(Box::new(ClockedOutput { stop, thread: Some(thread) }));
    Ok((engine, events))
}

fn run_clocked(mut renderer: Renderer, mut wav: Option<WavWriter>, stop: &AtomicBool) {
    let spec = renderer.spec();
    let began = Instant::now();
    let mut done_frames: u64 = 0;
    let mut buf = vec![0.0f32; spec.rate as usize / 10 * spec.channels];
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(10));
        let due = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX) * u64::from(spec.rate) / 1_000;
        while done_frames < due {
            let frames = usize::try_from(due - done_frames).unwrap_or(usize::MAX).min(buf.len() / spec.channels);
            let chunk = &mut buf[..frames * spec.channels];
            renderer.render(chunk);
            if let Some(w) = wav.as_mut() {
                for &s in chunk.iter() {
                    if let Err(e) = w.write_sample(s) {
                        tracing::error!(error = %e, "WAV output failed; continuing silently");
                        wav = None;
                        break;
                    }
                }
            }
            done_frames += frames as u64;
        }
    }
    if let Some(Err(e)) = wav.map(hound::WavWriter::finalize) {
        tracing::error!(error = %e, "can't finish the WAV output");
    }
}

#[derive(Debug)]
struct ClockedOutput {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ClockedOutput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(feature = "cpal")]
mod device {
    //! The cpal stream lives on its own thread (a stream is not `Send` on every platform) until
    //! the engine is dropped.

    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample};
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::super::BackendEvent;
    use super::super::decode::Spec;
    use super::super::engine::{Engine, Renderer, engine};
    use super::OutputError;

    pub(super) fn open() -> Result<(Engine, UnboundedReceiver<BackendEvent>), OutputError> {
        let (spec_tx, spec_rx) = mpsc::channel::<Result<Spec, OutputError>>();
        let (renderer_tx, renderer_rx) = mpsc::channel::<Renderer>();
        let (started_tx, started_rx) = mpsc::channel::<Result<(), OutputError>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("chorus-audio-device".into())
            .spawn(move || {
                let host = cpal::default_host();
                let Some(device) = host.default_output_device() else {
                    let _ = spec_tx.send(Err(OutputError::NoDevice));
                    return;
                };
                let config = match device.default_output_config() {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = spec_tx.send(Err(OutputError::Device(e.to_string())));
                        return;
                    }
                };
                let format = config.sample_format();
                let stream_config: cpal::StreamConfig = config.into();
                let spec = Spec { rate: stream_config.sample_rate, channels: usize::from(stream_config.channels) };
                let _ = spec_tx.send(Ok(spec));
                let Ok(renderer) = renderer_rx.recv() else { return };
                let stream = match format {
                    SampleFormat::F32 => build::<f32>(&device, &stream_config, renderer),
                    SampleFormat::I16 => build::<i16>(&device, &stream_config, renderer),
                    SampleFormat::U16 => build::<u16>(&device, &stream_config, renderer),
                    SampleFormat::I32 => build::<i32>(&device, &stream_config, renderer),
                    other => Err(OutputError::Device(format!("unsupported sample format {other}"))),
                }
                .and_then(|s| s.play().map(|()| s).map_err(|e| OutputError::Device(e.to_string())));
                match stream {
                    Ok(stream) => {
                        let _ = started_tx.send(Ok(()));
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = started_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| OutputError::Thread(e.to_string()))?;
        let spec = spec_rx.recv().map_err(|_| OutputError::Thread("the device thread stopped".into()))??;
        let (mut engine, renderer, events) = engine(spec);
        renderer_tx.send(renderer).map_err(|_| OutputError::Thread("the device thread stopped".into()))?;
        started_rx.recv().map_err(|_| OutputError::Thread("the device thread stopped".into()))??;
        engine.hold_output(Box::new(DeviceOutput { stop: Some(stop_tx), thread: Some(thread) }));
        Ok((engine, events))
    }

    /// A stream of `T` samples: the renderer fills an `f32` scratch buffer, converted on the way
    /// out. The scratch grows only if the device asks for a bigger buffer than ever before.
    fn build<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        mut renderer: Renderer,
    ) -> Result<cpal::Stream, OutputError>
    where
        T: SizedSample + FromSample<f32>,
    {
        let mut scratch = vec![0.0f32; 16_384];
        device
            .build_output_stream(
                *config,
                move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                    if scratch.len() < out.len() {
                        scratch.resize(out.len(), 0.0);
                    }
                    let buf = &mut scratch[..out.len()];
                    renderer.render(buf);
                    for (o, s) in out.iter_mut().zip(buf.iter()) {
                        *o = T::from_sample(*s);
                    }
                },
                |e| tracing::warn!(error = %e, "audio device"),
                None,
            )
            .map_err(|e| OutputError::Device(e.to_string()))
    }

    #[derive(Debug)]
    struct DeviceOutput {
        stop: Option<mpsc::Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for DeviceOutput {
        fn drop(&mut self) {
            drop(self.stop.take());
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::Position;

    use super::*;
    use crate::audio::test_audio;
    use crate::audio::{AudioBackend, LoadId, Source};

    /// Wait (in real time) for an `Ended` or `Failed`, with every event seen.
    fn wait_end(events: &mut UnboundedReceiver<BackendEvent>, within: Duration) -> Vec<BackendEvent> {
        let deadline = Instant::now() + within;
        let mut seen = Vec::new();
        loop {
            while let Ok(e) = events.try_recv() {
                let last = matches!(e, BackendEvent::Ended { .. } | BackendEvent::Failed { .. });
                seen.push(e);
                if last {
                    return seen;
                }
            }
            assert!(Instant::now() < deadline, "no end within {within:?}: {seen:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn silent_plays_in_real_time() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 14_400); // 0.3 s
        let (mut engine, mut events) = open(Output::Silent).unwrap();
        let began = Instant::now();
        engine.load(LoadId(1), Source::File(a), Position(0), true);
        let seen = wait_end(&mut events, Duration::from_secs(5));
        let took = began.elapsed();
        assert_eq!(
            seen,
            [BackendEvent::Started { load: LoadId(1) }, BackendEvent::Ended { load: LoadId(1), at: Position(300) }]
        );
        assert!(took >= Duration::from_millis(290), "played faster than real time: {took:?}");
        assert!(took < Duration::from_secs(2), "far slower than real time: {took:?}");
    }

    /// What the WAV output wrote is the track: every frame, in order, after some leading silence
    /// (the time to open and decode the first block).
    #[test]
    fn wav_renders_the_track_to_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000); // 0.5 s
        let wav = dir.path().join("out.wav");
        let (mut engine, mut events) = open(Output::Wav(wav.clone())).unwrap();
        engine.load(LoadId(1), Source::File(a), Position(0), true);
        wait_end(&mut events, Duration::from_secs(5));
        drop(engine); // stops the output and finishes the file

        let mut reader = hound::WavReader::open(&wav).unwrap();
        assert_eq!(reader.spec().sample_rate, DEFAULT_SPEC.rate);
        assert_eq!(reader.spec().channels, 2);
        let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let first = left.iter().position(|&x| x != 0.0).expect("the track is in the file");
        let played = &left[first..first + 24_000];
        let err = played.iter().zip(0u64..).map(|(&x, n)| (x - test_audio::ideal(n + 1)).abs()).fold(0.0, f32::max);
        // The sine starts at 0, so the first non-zero frame is frame 1 of the track.
        assert!(err < 1e-5, "max error {err}");
        assert!(left[first + 24_000..].iter().all(|&x| x == 0.0), "silence after the end");
    }

    /// Plays one second on the real default device. Not in the gate (no sound card there): run
    /// by hand with `cargo test -p chorus-client-core plays_on_the_device -- --ignored`.
    #[cfg(feature = "cpal")]
    #[test]
    #[ignore = "needs a sound device"]
    fn plays_on_the_device() {
        let dir = tempfile::tempdir().unwrap();
        let a = test_audio::sine(dir.path(), "a", "opus", 0, 48_000);
        let (mut engine, mut events) = open(Output::Device).unwrap();
        engine.set_volume(crate::audio::Volume::new(30));
        engine.load(LoadId(1), Source::File(a), Position(0), true);
        let seen = wait_end(&mut events, Duration::from_secs(5));
        assert_eq!(seen.last(), Some(&BackendEvent::Ended { load: LoadId(1), at: Position(1_000) }));
        assert_eq!(engine.underrun_frames(), 0);
    }
}
