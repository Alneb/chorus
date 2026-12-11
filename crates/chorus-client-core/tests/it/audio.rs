//! The audio engine against a real chorusd: signed stream URLs read over HTTP (with Range for
//! seeking), decoded, joined gaplessly and rendered to a WAV file that is then checked sample by
//! sample. No sound device needed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;
use std::time::{Duration, Instant};

use chorus_client_core::audio::output::{self, DEFAULT_SPEC, Output};
use chorus_client_core::audio::test_audio::{self, max_error};
use chorus_client_core::audio::{AudioBackend, BackendEvent, LoadId, Source};
use chorus_domain::id::TrackUid;
use chorus_domain::time::Position;
use tokio::sync::mpsc::UnboundedReceiver;

/// The two library tracks get real Opus files: one sine, cut at `cut` frames.
fn write_tracks(server: &support::Server, cut: u64, end: u64) {
    let dir = server.dir.path().join("lib/Sync/Burial/Untrue");
    std::fs::create_dir_all(&dir).unwrap();
    test_audio::sine(&dir, "01", "opus", 0, cut);
    test_audio::sine(&dir, "02", "opus", cut, end);
}

async fn stream_url(server: &support::Server, track: TrackUid) -> Source {
    let api = server.api();
    let t = api.track(track).await.unwrap();
    Source::Url(api.resolve(&t.stream_url.expect("the device key may stream")).unwrap().to_string())
}

async fn wait_end(events: &mut UnboundedReceiver<BackendEvent>) -> Vec<BackendEvent> {
    let mut seen = Vec::new();
    loop {
        let e = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .unwrap_or_else(|_| panic!("no end within 10 s: {seen:?}"))
            .expect("the engine stopped");
        let last = matches!(e, BackendEvent::Ended { .. } | BackendEvent::Failed { .. });
        seen.push(e);
        if last {
            return seen;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_streamed_tracks_play_gaplessly_into_a_wav() {
    let server = support::start().await;
    let (cut, end) = (36_000, 72_000); // 0.75 s each
    write_tracks(&server, cut, end);
    let (a, b) = (stream_url(&server, server.tracks[0].0).await, stream_url(&server, server.tracks[1].0).await);
    let wav = server.dir.path().join("out.wav");

    let (mut engine, mut events) = output::open(Output::Wav(wav.clone())).unwrap();
    engine.load(LoadId(1), a, Position(0), true);
    engine.preload(LoadId(2), b);
    let seen = wait_end(&mut events).await;
    assert_eq!(
        seen,
        [
            BackendEvent::Started { load: LoadId(1) },
            BackendEvent::Advanced { from: LoadId(1), ended_at: Position(750), load: LoadId(2) },
            BackendEvent::Ended { load: LoadId(2), at: Position(750) },
        ]
    );
    assert_eq!(engine.underrun_frames(), 0);
    drop(engine);

    let mut reader = hound::WavReader::open(&wav).unwrap();
    assert_eq!(reader.spec().sample_rate, DEFAULT_SPEC.rate);
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    // Leading silence (opening and the first decode), then the sine. Opus starts near, not at,
    // zero: find the start as the first clearly audible frame and line it up with the sine.
    let first = samples.chunks(2).position(|f| f[0].abs() > 1e-3).expect("audio in the file");
    let start = (first.saturating_sub(4)..=first)
        .min_by(|&x, &y| {
            let e = |s: usize| max_error(&samples[2 * s..2 * (s + 2_000)], 0);
            e(x).total_cmp(&e(y))
        })
        .unwrap();
    let played = &samples[2 * start..];
    let frames = usize::try_from(end).unwrap();
    let err = max_error(&played[..2 * frames], 0);
    assert!(err < 0.02, "max error {err} over both tracks (a gap or a click at the seam?)");
    assert!(played[2 * frames..].iter().all(|&x| x.abs() < 1e-3), "silence after the end");
}

/// Starting a streamed track at 2 s seeks over HTTP (Range): the engine fails if the server
/// can't, and plays only the last second in real time.
#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_track_starts_mid_way() {
    let server = support::start().await;
    write_tracks(&server, 3 * 48_000, 4 * 48_000);
    let a = stream_url(&server, server.tracks[0].0).await;
    let (mut engine, mut events) = output::open(Output::Silent).unwrap();
    let began = Instant::now();
    engine.load(LoadId(1), a, Position(2_000), true);
    let seen = wait_end(&mut events).await;
    let took = began.elapsed();
    assert_eq!(
        seen,
        [BackendEvent::Started { load: LoadId(1) }, BackendEvent::Ended { load: LoadId(1), at: Position(3_000) }]
    );
    assert!(took >= Duration::from_millis(990) && took < Duration::from_secs(3), "{took:?}");
}
