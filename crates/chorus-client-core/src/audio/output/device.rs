//! The cpal stream lives on its own thread (a stream is not `Send` on every platform) until the engine is
//! dropped. When its device goes (a headset unplugged, a dock left), the same thread opens another on the
//! system's default device of that moment and the music goes on where it was: the clock is the renderer,
//! and nobody asks it for samples meanwhile. With no device at all it waits for one.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::BackendEvent;
use super::super::decode::Spec;
use super::super::engine::{Engine, Renderer, engine};
use super::OutputError;

/// Between two tries to find a device.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// What the device's thread is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    Stop,
    /// The stream with this number plays no more.
    Lost(u32),
}

/// The renderer while a stream has it: the stream's end, or its failure to begin, gives it back.
struct Lent<R: Send + 'static> {
    held: Option<R>,
    back: Sender<R>,
}

impl<R: Send> Drop for Lent<R> {
    fn drop(&mut self) {
        if let Some(r) = self.held.take() {
            // Nobody waits for it when the engine is going.
            let _ = self.back.send(r);
        }
    }
}

/// The default device of this moment, and the format it likes.
fn device_now() -> Result<(cpal::Device, SampleFormat, cpal::StreamConfig), OutputError> {
    let device = cpal::default_host().default_output_device().ok_or(OutputError::NoDevice)?;
    let config = device.default_output_config().map_err(|e| OutputError::Device(e.to_string()))?;
    Ok((device, config.sample_format(), config.into()))
}

pub(super) fn open() -> Result<(Engine, UnboundedReceiver<BackendEvent>), OutputError> {
    let (spec_tx, spec_rx) = mpsc::channel::<Result<Spec, OutputError>>();
    let (renderer_tx, renderer_rx) = mpsc::channel::<Renderer>();
    let (started_tx, started_rx) = mpsc::channel::<Result<(), OutputError>>();
    let (words, heard) = mpsc::channel::<Word>();
    let tell = words.clone();
    let thread = std::thread::Builder::new()
        .name("chorus-audio-device".into())
        .spawn(move || {
            let spec = match device_now() {
                Ok((_, _, config)) => Spec { rate: config.sample_rate, channels: usize::from(config.channels) },
                Err(e) => {
                    let _ = spec_tx.send(Err(e));
                    return;
                }
            };
            let _ = spec_tx.send(Ok(spec));
            let Ok(renderer) = renderer_rx.recv() else { return };
            let (back_tx, back) = mpsc::channel();
            let start = |renderer, number| {
                stream(spec, Lent { held: Some(renderer), back: back_tx.clone() }, number, tell.clone())
            };
            match start(renderer, 0) {
                Ok(first) => {
                    let _ = started_tx.send(Ok(()));
                    keep_playing(first, &heard, &back, start, LOOK_AGAIN);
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
    engine.hold_output(Box::new(DeviceOutput { words, thread: Some(thread) }));
    Ok((engine, events))
}

/// Hold `stream` until told to stop, with another in its place whenever it is lost.
fn keep_playing<R, S>(
    stream: S,
    heard: &Receiver<Word>,
    back: &Receiver<R>,
    mut start: impl FnMut(R, u32) -> Result<S, OutputError>,
    wait: Duration,
) {
    let mut playing = Some(stream);
    let mut number = 0;
    loop {
        match heard.recv() {
            // Told more than once, or late: one already replaced.
            Ok(Word::Lost(n)) if n != number => continue,
            Ok(Word::Lost(_)) => {}
            Ok(Word::Stop) | Err(_) => return,
        }
        drop(playing.take());
        let mut quiet = false;
        while playing.is_none() {
            let Ok(renderer) = back.recv() else { return };
            number += 1;
            match start(renderer, number) {
                Ok(next) => {
                    tracing::info!("the sound goes on, on another device");
                    playing = Some(next);
                }
                Err(e) => {
                    if !quiet {
                        tracing::warn!(error = %e, "no device to go on with; waiting for one");
                        quiet = true;
                    }
                    match heard.recv_timeout(wait) {
                        Ok(Word::Lost(_)) | Err(RecvTimeoutError::Timeout) => {}
                        Ok(Word::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        }
    }
}

/// A playing stream on the default device, in the engine's own rate and channels: the system converts for
/// a device that likes others.
fn stream(spec: Spec, renderer: Lent<Renderer>, number: u32, words: Sender<Word>) -> Result<cpal::Stream, OutputError> {
    let (device, format, mut config) = device_now()?;
    config.sample_rate = spec.rate;
    config.channels = u16::try_from(spec.channels).unwrap_or(2);
    let lost = move |e: cpal::Error| match e.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable => {
            tracing::warn!(error = %e, "the audio device went");
            let _ = words.send(Word::Lost(number));
        }
        _ => tracing::warn!(error = %e, "audio device"),
    };
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, renderer, lost),
        SampleFormat::I16 => build::<i16>(&device, &config, renderer, lost),
        SampleFormat::U16 => build::<u16>(&device, &config, renderer, lost),
        SampleFormat::I32 => build::<i32>(&device, &config, renderer, lost),
        other => Err(OutputError::Device(format!("unsupported sample format {other}"))),
    }?;
    stream.play().map_err(|e| OutputError::Device(e.to_string()))?;
    Ok(stream)
}

/// A stream of `T` samples: the renderer fills an `f32` scratch buffer, converted on the way
/// out. The scratch grows only if the device asks for a bigger buffer than ever before.
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut renderer: Lent<Renderer>,
    lost: impl FnMut(cpal::Error) + Send + 'static,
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
                if let Some(r) = renderer.held.as_mut() {
                    r.render(buf);
                }
                for (o, s) in out.iter_mut().zip(buf.iter()) {
                    *o = T::from_sample(*s);
                }
            },
            lost,
            None,
        )
        .map_err(|e| OutputError::Device(e.to_string()))
}

#[derive(Debug)]
struct DeviceOutput {
    words: Sender<Word>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for DeviceOutput {
    fn drop(&mut self) {
        let _ = self.words.send(Word::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The device goes, two tries find none, then there is one: the same renderer plays on, and a late word
    /// about the first stream takes nothing away from the second.
    #[test]
    fn a_lost_device_gives_the_renderer_to_the_next() {
        let (back_tx, back) = mpsc::channel();
        let (words, heard) = mpsc::channel();
        let lend = |renderer: &'static str| Lent { held: Some(renderer), back: back_tx.clone() };
        let mut tries = Vec::new();
        for w in [Word::Lost(0), Word::Lost(0), Word::Lost(0)] {
            words.send(w).unwrap();
        }
        let start = |renderer: &'static str, number| {
            tries.push((renderer, number));
            let taken = lend(renderer);
            if number == 3 {
                // Late words of the old stream, then the end.
                words.send(Word::Lost(0)).unwrap();
                words.send(Word::Stop).unwrap();
                return Ok(taken);
            }
            Err(OutputError::NoDevice)
        };
        keep_playing(lend("the renderer"), &heard, &back, start, Duration::from_millis(1));
        assert_eq!(tries, [("the renderer", 1), ("the renderer", 2), ("the renderer", 3)]);
        assert_eq!(back.try_recv(), Ok("the renderer"), "the last stream ended with the engine");
    }
}
