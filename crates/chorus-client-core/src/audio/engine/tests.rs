//! The engine's tests: every event and sample against files made with ffmpeg.

use std::path::Path;
use std::time::Instant;

use super::*;
use crate::audio::sound::SoundSettings;
use crate::audio::test_audio::{self, RATE, max_error};

const STEREO_48K: Spec = Spec { rate: RATE, channels: 2 };

struct Rig {
    engine: Engine,
    renderer: Renderer,
    events: UnboundedReceiver<BackendEvent>,
    seen: Vec<BackendEvent>,
}

impl Rig {
    fn new(spec: Spec) -> Self {
        let (engine, renderer, events) = engine(spec);
        Self { engine, renderer, events, seen: Vec::new() }
    }

    /// Play like a device would, but only what is ready: a test never underruns, so any
    /// silence in the result is the engine's. Stops when `done` holds for the events so far.
    fn pull_until(&mut self, done: impl Fn(&[BackendEvent]) -> bool) -> Vec<f32> {
        let ch = self.renderer.spec().channels;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut out = Vec::new();
        loop {
            while let Ok(e) = self.events.try_recv() {
                self.seen.push(e);
            }
            if done(&self.seen) {
                return out;
            }
            assert!(Instant::now() < deadline, "timed out; events so far: {:?}", self.seen);
            let n = self.renderer.available().min(4_800 * ch);
            let mut buf = vec![0.0; n - n % ch];
            // Also with nothing ready: markers due now (an `End`) are acted on.
            self.renderer.render(&mut buf);
            if buf.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
            out.extend_from_slice(&buf);
        }
    }

    /// Pull about `frames` frames.
    fn pull_frames(&mut self, frames: usize) -> Vec<f32> {
        let ch = self.renderer.spec().channels;
        let mut out = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        while out.len() < frames * ch {
            assert!(Instant::now() < deadline, "timed out pulling");
            let n = self.renderer.available().min(frames * ch - out.len());
            let mut buf = vec![0.0; n - n % ch];
            self.renderer.render(&mut buf);
            if buf.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
            out.extend_from_slice(&buf);
        }
        out
    }
}

fn ended(events: &[BackendEvent]) -> bool {
    events.iter().any(|e| matches!(e, BackendEvent::Ended { .. } | BackendEvent::Failed { .. }))
}

fn file(p: &Path) -> Source {
    Source::File(p.to_owned())
}

#[test]
fn a_track_plays_to_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "opus", 0, 48_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    let s = rig.pull_until(ended);
    assert_eq!(
        rig.seen,
        [BackendEvent::Started { load: LoadId(1) }, BackendEvent::Ended { load: LoadId(1), at: Position(1_000) }]
    );
    assert_eq!(s.len(), 2 * 48_000);
    let err = max_error(&s, 0);
    assert!(err < 0.02, "max error {err}");
    assert_eq!(rig.engine.position(), Position(1_000));
    assert_eq!(rig.engine.underrun_frames(), 0);
}

/// An output that asks all the time hears nothing until there is enough to go on with: a load and a
/// seek both wait for their head start, and one shorter than that starts with all it has.
#[test]
fn a_start_waits_for_its_head_start() {
    let dir = tempfile::tempdir().unwrap();
    let long = test_audio::sine(dir.path(), "long", "opus", 0, 48_000);
    let short = test_audio::sine(dir.path(), "short", "flac", 0, 2_400);
    let head = RATE as usize / 10 * 2;
    let begin = |rig: &mut Rig| {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut frame = [0.0; 2];
        loop {
            assert!(Instant::now() < deadline, "never began");
            rig.renderer.render(&mut frame);
            if rig.renderer.current.is_some() {
                return rig.renderer.available() + frame.len();
            }
            std::hint::spin_loop();
        }
    };
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&long), Position(0), true);
    assert!(begin(&mut rig) >= head);
    rig.engine.seek(Position(500));
    assert!(begin(&mut rig) >= head, "after a seek");
    rig.engine.load(LoadId(2), file(&short), Position(0), true);
    assert_eq!(begin(&mut rig), 2 * 2_400, "all of it");
    assert_eq!(rig.engine.underrun_frames(), 0);
}

/// The point of the engine: two files of one sine, joined at a frame no codec frame size
/// divides, come out as the one sine: no gap, no overlap, no click at the seam.
#[test]
fn gapless_across_two_files() {
    let dir = tempfile::tempdir().unwrap();
    for (ext, tolerance) in [("opus", 0.02), ("flac", 1e-5), ("mp3", 0.005), ("ogg", 0.02)] {
        let a = test_audio::sine(dir.path(), "a", ext, 0, 72_000);
        let b = test_audio::sine(dir.path(), "b", ext, 72_000, 144_000);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), file(&a), Position(0), true);
        rig.engine.preload(LoadId(2), file(&b));
        let s = rig.pull_until(ended);
        assert_eq!(
            rig.seen,
            [
                BackendEvent::Started { load: LoadId(1) },
                BackendEvent::Advanced { from: LoadId(1), ended_at: Position(1_500), load: LoadId(2) },
                BackendEvent::Ended { load: LoadId(2), at: Position(1_500) },
            ],
            "{ext}"
        );
        assert_eq!(s.len() / 2, 144_000, "{ext}: every frame of both files, nothing more");
        let err = max_error(&s, 0);
        assert!(err < tolerance, "{ext}: max error {err} (a gap or a click at the seam)");
        assert_eq!(rig.engine.underrun_frames(), 0, "{ext}");
    }
}

#[test]
fn seek_restarts_at_the_exact_frame_without_a_new_start() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 3 * 48_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    let before = rig.pull_frames(24_000);
    assert!(max_error(&before, 0) < 1e-5);
    rig.engine.seek(Position(2_000));
    assert_eq!(rig.engine.position(), Position(2_000), "at once, before any audio of it is heard");
    let after = rig.pull_until(ended);
    assert_eq!(after.len() / 2, 48_000, "the last second");
    assert!(max_error(&after, 96_000) < 1e-5, "continues from frame 96 000");
    assert_eq!(
        rig.seen,
        [BackendEvent::Started { load: LoadId(1) }, BackendEvent::Ended { load: LoadId(1), at: Position(3_000) }]
    );
}

/// A seek in the last half second of a track, after the decoder has moved on to the
/// preloaded one: it belongs to the track being heard, and the gapless switch still follows.
#[test]
fn a_seek_just_before_a_gapless_switch_stays_in_the_track_heard() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 72_000);
    let b = test_audio::sine(dir.path(), "b", "flac", 72_000, 144_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    rig.engine.preload(LoadId(2), file(&b));
    rig.pull_frames(60_000); // 1.25 s into a; the ring (0.5 s) already reaches into b
    std::thread::sleep(Duration::from_millis(50)); // let the decoder fill the ring
    rig.engine.seek(Position(500));
    let s = rig.pull_until(ended);
    assert_eq!(s.len() / 2, 144_000 - 24_000, "a from 0.5 s, then all of b");
    assert!(max_error(&s, 24_000) < 1e-5);
    assert_eq!(
        rig.seen,
        [
            BackendEvent::Started { load: LoadId(1) },
            BackendEvent::Advanced { from: LoadId(1), ended_at: Position(1_500), load: LoadId(2) },
            BackendEvent::Ended { load: LoadId(2), at: Position(1_500) },
        ]
    );
}

#[test]
fn a_pause_fades_out_and_play_goes_on_where_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 48_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    let mut s = rig.pull_frames(12_000);
    assert_eq!(rig.engine.position(), Position(250));
    assert!(max_error(&s, 0) < 1e-5);
    rig.engine.pause();
    // 150 ms to silence, each part no louder than the one before.
    let faded = rig.pull_frames(7_200);
    let peaks: Vec<f32> = faded.chunks(1_440).map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs()))).collect();
    assert!(peaks.windows(2).all(|w| w[1] < w[0]), "quieter and quieter: {peaks:?}");
    assert!(
        peaks[0] < test_audio::AMPLITUDE + 1e-3 && *peaks.last().unwrap() < test_audio::AMPLITUDE * 0.12,
        "{peaks:?}"
    );
    let mut quiet = vec![1.0; 9_600];
    rig.renderer.render(&mut quiet);
    assert!(quiet.iter().all(|&x| x == 0.0), "silence while paused");
    assert_eq!(rig.engine.position(), Position(400));
    rig.engine.play();
    s.extend(faded);
    let back = rig.pull_until(ended);
    assert!(back[0].abs() < 1e-2, "no click");
    s.extend(&back);
    assert_eq!(s.len() / 2, 48_000, "nothing lost or repeated across the pause");
    // Whole again after 30 ms.
    let whole: u16 = 12_000 + 7_200 + 1_440;
    assert!(max_error(&s[usize::from(whole) * 2..], whole.into()) < 1e-5);
}

/// A pause just before the end waits there: the next song is not begun by its fade.
#[test]
fn a_pause_fades_no_further_than_its_track() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
    let b = test_audio::sine(dir.path(), "b", "flac", 24_000, 48_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    rig.engine.preload(LoadId(2), file(&b));
    let mut heard = rig.pull_frames(22_000).len();
    // Its last 2 000 frames are decoded, and more of the next one: only the pause stops it.
    let deadline = Instant::now() + Duration::from_secs(20);
    while rig.renderer.available() < 3_000 * 2 {
        assert!(Instant::now() < deadline, "the next song never came");
        std::thread::sleep(Duration::from_millis(1));
    }
    rig.engine.pause();
    let mut rest = vec![0.0; 19_200];
    rig.renderer.render(&mut rest);
    std::thread::sleep(Duration::from_millis(50));
    while let Ok(e) = rig.events.try_recv() {
        rig.seen.push(e);
    }
    assert_eq!(rig.seen, [BackendEvent::Started { load: LoadId(1) }]);
    assert_eq!(rig.engine.position(), Position(500));
    heard += 2_000 * 2;
    rig.engine.play();
    heard += rig.pull_until(ended).len();
    assert_eq!(heard / 2, 48_000);
}

/// A load that starts paused announces nothing (the player begins the play itself on play).
#[test]
fn a_paused_load_waits_and_announces_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(250), false);
    std::thread::sleep(Duration::from_millis(100));
    let mut quiet = vec![1.0; 9_600];
    rig.renderer.render(&mut quiet);
    assert!(quiet.iter().all(|&x| x == 0.0));
    assert_eq!(rig.engine.position(), Position(250));
    rig.engine.play();
    let s = rig.pull_until(ended);
    assert_eq!(s.len() / 2, 12_000);
    assert_eq!(rig.seen, [BackendEvent::Ended { load: LoadId(1), at: Position(500) }]);
}

#[test]
fn volume_scales_the_amplitude() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.set_volume(Volume::new(50));
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    let s = rig.pull_until(ended);
    let peak = s.iter().copied().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!((peak - test_audio::AMPLITUDE * 0.25).abs() < 1e-3, "50 % → ×0.25, peak {peak}");
}

#[test]
fn failures_are_reported_for_the_right_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), Source::File(dir.path().join("missing.opus")), Position(0), true);
    rig.pull_until(ended);
    assert!(matches!(rig.seen.as_slice(), [BackendEvent::Failed { load: LoadId(1), .. }]), "{:?}", rig.seen);

    // A broken preload fails alone; the current track plays on and ends normally.
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 24_000);
    let junk = dir.path().join("junk.opus");
    std::fs::write(&junk, b"not audio at all").unwrap();
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    rig.engine.preload(LoadId(2), file(&junk));
    let s = rig.pull_until(|e| e.iter().any(|e| matches!(e, BackendEvent::Ended { .. })));
    assert_eq!(s.len() / 2, 24_000);
    // Played faster than real time, the song may end before the broken file was looked at.
    rig.pull_until(|e| e.iter().any(|e| matches!(e, BackendEvent::Failed { load: LoadId(2), .. })));
    assert!(rig.seen.contains(&BackendEvent::Ended { load: LoadId(1), at: Position(500) }));
}

#[test]
fn stop_silences_and_a_new_load_plays() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 48_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    rig.pull_frames(4_800);
    rig.engine.stop();
    std::thread::sleep(Duration::from_millis(20));
    let mut quiet = vec![1.0; 9_600];
    rig.renderer.render(&mut quiet);
    assert!(quiet.iter().all(|&x| x == 0.0));
    rig.engine.load(LoadId(2), file(&a), Position(500), true);
    let s = rig.pull_until(|e| e.iter().any(|e| matches!(e, BackendEvent::Ended { load: LoadId(2), .. })));
    assert_eq!(s.len() / 2, 24_000);
    assert!(max_error(&s, 24_000) < 1e-5);
}

/// A 48 kHz file on a 44.1 kHz output keeps its duration (and its pitch).
#[test]
fn a_resampled_track_keeps_its_length() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "opus", 0, 48_000);
    let mut rig = Rig::new(Spec { rate: 44_100, channels: 2 });
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    let s = rig.pull_until(ended);
    assert_eq!(s.len() / 2, 44_100);
    assert_eq!(rig.seen.last(), Some(&BackendEvent::Ended { load: LoadId(1), at: Position(1_000) }));
}

/// Gapless also where the output has another rate: the resampler runs on into the next song.
#[test]
fn gapless_across_two_resampled_files() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 50_021);
    let b = test_audio::sine(dir.path(), "b", "flac", 50_021, 96_000);
    let mut rig = Rig::new(Spec { rate: 44_100, channels: 2 });
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    rig.engine.preload(LoadId(2), file(&b));
    let s = rig.pull_until(ended);
    assert_eq!(rig.seen.len(), 3, "started, advanced, ended: {:?}", rig.seen);
    assert_eq!(s.len() / 2, 88_200);
    let sine = |n: usize| {
        let t = chorus_domain::num::float(n) / 44_100.0;
        test_audio::AMPLITUDE * (2.0 * std::f32::consts::PI * test_audio::FREQ * t).sin()
    };
    let heard = s.as_chunks::<2>().0.iter().enumerate().skip(2_000).take(84_000);
    let worst = heard.map(|(n, f)| (f[0] - sine(n)).abs()).fold(0.0, f32::max);
    assert!(worst < 0.01, "off by {worst} (a dip or a click at the seam)");
}

/// Twice as fast: half the time, and the positions are still the song's own.
#[test]
fn a_faster_song_ends_sooner_at_its_own_end() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "flac", 0, 96_000);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.sound().set(SoundSettings { speed: Speed::of_percent(200), ..SoundSettings::default() });
    rig.engine.load(LoadId(1), file(&a), Position(0), true);
    let first = rig.pull_frames(12_000).len();
    assert!(rig.engine.position().0.abs_diff(500) <= 2, "{:?}", rig.engine.position());
    // As recorded again, from what isn't decoded yet.
    rig.engine.sound().set(SoundSettings::default());
    let samples = first + rig.pull_until(ended).len();
    let frames = samples / 2;
    assert!((60_000..90_000).contains(&frames), "{frames} frames");
    let BackendEvent::Ended { at, .. } = rig.seen.last().unwrap() else { panic!("{:?}", rig.seen) };
    assert!(at.0.abs_diff(2_000) <= 2, "{at:?}");
}

/// The music ran out on a connection that went dead: whatever is asked next is answered at once.
#[test]
fn a_dead_connection_holds_nothing_up() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "wav", 0, 480_000);
    let bytes = std::fs::read(&a).unwrap();
    let starved = || {
        let server = test_audio::stalling(bytes.clone(), bytes.len() / 3);
        let mut rig = Rig::new(STEREO_48K);
        rig.engine.load(LoadId(1), Source::Url(server.url.into()), Position(0), true);
        rig.pull_frames(96_000);
        let mut last = Instant::now();
        while last.elapsed() < Duration::from_millis(200) {
            let mut buf = vec![0.0; rig.renderer.available() / 2 * 2];
            rig.renderer.render(&mut buf);
            if buf.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            } else {
                last = Instant::now();
            }
        }
        rig
    };
    // Far less than the half minute such a read takes to fail, and enough for a busy computer.
    let soon = |begun: Instant, what: &str| assert!(begun.elapsed() < Duration::from_secs(2), "{what}");
    let well = |rig: &mut Rig| {
        while let Ok(e) = rig.events.try_recv() {
            rig.seen.push(e);
        }
        assert!(!rig.seen.iter().any(|e| matches!(e, BackendEvent::Failed { .. })), "{:?}", rig.seen);
    };

    let mut rig = starved();
    let begun = Instant::now();
    rig.engine.seek(Position(8_000));
    let s = rig.pull_frames(4_800);
    soon(begun, "a seek");
    assert!(max_error(&s, 384_000) < 1e-3);
    well(&mut rig);

    let mut rig = starved();
    let begun = Instant::now();
    rig.engine.load(LoadId(2), file(&a), Position(0), true);
    let s = rig.pull_frames(4_800);
    soon(begun, "a skip");
    assert!(max_error(&s, 0) < 1e-3);
    well(&mut rig);

    let mut rig = starved();
    let begun = Instant::now();
    rig.engine.stop();
    while rig.engine.shared.overtaken() {
        soon(begun, "a stop");
        std::thread::sleep(Duration::from_millis(1));
    }
    well(&mut rig);

    let rig = starved();
    let begun = Instant::now();
    drop(rig.engine);
    soon(begun, "the end");
}

/// The network is slow in the middle of a song: that is said once, the position stands still, and the song goes on
/// where it stopped.
#[test]
fn a_song_that_runs_dry_says_so_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let a = test_audio::sine(dir.path(), "a", "wav", 0, 480_000);
    let bytes = std::fs::read(&a).unwrap();
    let server = test_audio::stalling(bytes.clone(), bytes.len() / 3);
    let mut rig = Rig::new(STEREO_48K);
    rig.engine.load(LoadId(1), Source::Url(server.url.clone().into()), Position(0), true);
    rig.pull_frames(96_000);
    // As a device asks: also when nothing is there.
    let until = |rig: &mut Rig, what: BackendEvent| {
        let begun = Instant::now();
        loop {
            while let Ok(e) = rig.events.try_recv() {
                rig.seen.push(e);
            }
            if rig.seen.contains(&what) {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "no {what:?}: {:?}", rig.seen);
            rig.renderer.render(&mut [0.0; 960]);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until(&mut rig, BackendEvent::Dry { load: LoadId(1) });
    let stopped = rig.engine.position();
    rig.renderer.render(&mut vec![0.0; 9_600]);
    assert_eq!(rig.engine.position(), stopped);

    server.go.store(true, Ordering::SeqCst);
    until(&mut rig, BackendEvent::Flows { load: LoadId(1) });
    rig.pull_until(ended);
    let told = |what: &BackendEvent| rig.seen.iter().filter(|e| *e == what).count();
    assert_eq!(told(&BackendEvent::Dry { load: LoadId(1) }), 1, "{:?}", rig.seen);
    let BackendEvent::Ended { at, .. } = rig.seen.last().unwrap() else { panic!("{:?}", rig.seen) };
    assert!(at.0.abs_diff(10_000) <= 2, "{at:?}");
}
