//! A deterministic synthetic library, written straight into a store (no audio files, except a
//! handful of real ones for the first-byte budgets).
//!
//! **Shape**, chosen to look like a real collection rather than a uniform grid, because query
//! plans and FTS behave differently on skewed data:
//! * artists have 1–8 albums (most have 1–3), albums 6–18 tracks, a few have two discs;
//! * about 1 in 12 albums is a compilation ("Various Artists", per-track artists);
//! * about 1 in 8 tracks credits a second artist (`feat.`, `&`);
//! * names mix ASCII with diacritics (`Ólafur`, `Sigur Rós`-like), so FTS's diacritic folding is
//!   exercised; codecs mix opus / flac / mp3 / vorbis / aac.
//!
//! **Deterministic:** a fixed-seed xorshift, so two runs at the same size build the same library
//! and measurements are comparable across commits. [`GENERATOR_VERSION`] names the cache file;
//! bump it whenever the shape changes.

use std::path::Path;

use anyhow::{Context, Result};
use chorus_domain::audio::Codec;
use chorus_domain::path::LibPath;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::{EditionFacts, NewLocalFile, ScanCounts, Store, StoreOptions, TagArtist, TagFacts};

/// Bump when the generated shape or the schema changes (cached databases are keyed by it).
/// 2: the migrations were squashed into `0001_schema.sql`.
// 3: rows under the real library root (was a made-up "/perf-library"; streams 404ed), session 013.
pub const GENERATOR_VERSION: u32 = 3;

/// Upserts per write transaction (the scanner batches the same way).
const BATCH: usize = 1000;

/// A tiny, fixed-seed PRNG: no dependency, identical output everywhere.
#[derive(Debug)]
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub const fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: u32, hi: u32) -> u32 {
        let span = u64::from(hi - lo + 1);
        lo + u32::try_from(self.next() % span).unwrap_or(0)
    }

    /// True with probability `1/n`.
    pub fn one_in(&mut self, n: u64) -> bool {
        self.next().is_multiple_of(n)
    }

    pub fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        let i = usize::try_from(self.next() % xs.len() as u64).unwrap_or(0);
        &xs[i]
    }
}

const SYLLABLES: &[&str] = &[
    "ka", "ri", "bou", "mo", "na", "lu", "sig", "ur", "rós", "ó", "la", "fur", "ar", "nal", "ds", "be", "ach", "hou",
    "se", "ti", "rä", "me", "ö", "dag", "fé", "lix", "son", "ja", "mi", "ro", "zé", "ña", "vel", "to",
];
const WORDS: &[&str] = &[
    "night", "swim", "river", "glass", "summer", "ghost", "echo", "paper", "light", "tide", "north", "velvet", "orbit",
    "hollow", "ember", "signal", "winter", "garden", "static", "harbour", "señal", "lumière", "nacht", "océano",
    "silver", "fever", "atlas", "meadow", "neon", "drift",
];

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn name(rng: &mut Rng, syllables: u32) -> String {
    let n = (0..syllables).map(|_| *rng.pick(SYLLABLES)).collect::<String>();
    capitalise(&n)
}

fn artist_name(rng: &mut Rng, i: usize) -> String {
    // The index keeps names unique (collisions would merge artists and skew the counts).
    let base = if rng.one_in(3) {
        let (first, n) = (name(rng, 2), rng.range(2, 3));
        format!("{first} {}", name(rng, n))
    } else {
        format!("The {}", capitalise(rng.pick(WORDS)))
    };
    format!("{base} {i}")
}

fn title(rng: &mut Rng) -> String {
    let words = rng.range(1, 4);
    (0..words).map(|_| capitalise(rng.pick(WORDS))).collect::<Vec<_>>().join(" ")
}

fn codec(rng: &mut Rng) -> (Codec, &'static str, u32) {
    match rng.range(0, 9) {
        0..=3 => (Codec::Opus, "opus", 160),
        4..=6 => (Codec::Flac, "flac", 900),
        7 => (Codec::Mp3, "mp3", 320),
        8 => (Codec::Vorbis, "ogg", 192),
        _ => (Codec::Aac, "m4a", 256),
    }
}

/// What was generated.
#[derive(Debug, Clone, Copy, Default)]
pub struct SynthCounts {
    pub artists: usize,
    pub albums: usize,
    pub tracks: usize,
}

/// One planned track (paths are relative to the library root).
#[derive(Debug, Clone)]
pub struct Planned {
    pub file: NewLocalFile,
}

/// Plan `tracks` tracks. Pure, so it is unit-tested without a database.
pub fn plan(tracks: usize) -> (Vec<Planned>, SynthCounts) {
    let mut rng = Rng::new(0x00c4_0905);
    let mut out = Vec::with_capacity(tracks);
    let mut counts = SynthCounts::default();
    let mut artist_i = 0;
    let mut performers: Vec<String> = Vec::new();
    while out.len() < tracks {
        let artist = artist_name(&mut rng, artist_i);
        artist_i += 1;
        counts.artists += 1;
        performers.push(artist.clone());
        // Skewed: most artists have few albums.
        let albums = if rng.one_in(6) { rng.range(4, 8) } else { rng.range(1, 3) };
        for a in 0..albums {
            if out.len() >= tracks {
                break;
            }
            counts.albums += 1;
            let compilation = rng.one_in(12) && performers.len() > 10;
            let album_artist = if compilation { "Various Artists".to_owned() } else { artist.clone() };
            let album = format!("{} {a}", title(&mut rng));
            let year = rng.range(1962, 2026);
            let discs = if rng.one_in(15) { 2 } else { 1 };
            let per_disc = rng.range(6, 18);
            let (codec, ext, kbps) = codec(&mut rng);
            for disc in 1..=discs {
                for n in 1..=per_disc {
                    if out.len() >= tracks {
                        break;
                    }
                    let performer = if compilation { rng.pick(&performers).clone() } else { artist.clone() };
                    let mut artists = vec![TagArtist { name: performer, join: String::new(), mbid: None }];
                    if rng.one_in(8) && performers.len() > 1 {
                        artists[0].join = if rng.one_in(2) { " feat. ".into() } else { " & ".into() };
                        let guest = rng.pick(&performers).clone();
                        if guest == artists[0].name {
                            artists[0].join = String::new();
                        } else {
                            artists.push(TagArtist { name: guest, join: String::new(), mbid: None });
                        }
                    }
                    let song = title(&mut rng);
                    let rel = format!("Synth/{album_artist}/{album} ({year})/{disc}-{n:02} {song}.{ext}");
                    let Ok(path) = LibPath::existing(&rel) else { continue };
                    let secs = rng.range(95, 420);
                    out.push(Planned {
                        file: NewLocalFile {
                            path,
                            codec,
                            size: u64::from(secs) * u64::from(kbps) * 125,
                            mtime: UnixMs(1_700_000_000_000),
                            duration: Some(DurationMs(u64::from(secs) * 1000)),
                            bitrate_kbps: Some(kbps),
                            sample_rate: Some(48_000),
                            channels: Some(2),
                            has_lrc: false,
                            raw_tags: None,
                            tags: TagFacts {
                                title: song,
                                artists,
                                album: album.clone(),
                                album_artists: vec![TagArtist {
                                    name: album_artist.clone(),
                                    join: String::new(),
                                    mbid: None,
                                }],
                                disc: (discs > 1).then_some(disc),
                                track: Some(n),
                                edition: EditionFacts::dated(i32::try_from(year).unwrap_or(2000)),
                                recording_mbid: None,
                                release_mbid: None,
                                isrcs: Vec::new(),
                                people: Vec::new(),
                                genres: Vec::new(),
                            },
                            explicit: false,
                        },
                    });
                }
            }
        }
    }
    counts.tracks = out.len();
    (out, counts)
}

/// Write the planned library into a new store at `db`, logging progress (a 100k build takes a
/// while and must not look hung).
/// `root`: the library directory the rows live under, the same absolute path `chorusd serve
/// --root` gets, so the real files at its end can be streamed (a made-up root 404s them).
pub async fn build(db: &Path, root: &str, tracks: usize) -> Result<SynthCounts> {
    let (planned, counts) = plan(tracks);
    eprintln!(
        "synth: planned {} tracks / {} albums / {} artists; writing {}",
        counts.tracks,
        counts.albums,
        counts.artists,
        db.display()
    );
    let store = Store::open(db, &StoreOptions::default()).await.context("open the synthetic store")?;
    let scan = store.begin_scan(store.seed_library_dir(root).await?).await?;
    let started = std::time::Instant::now();
    for (i, chunk) in planned.chunks(BATCH).enumerate() {
        let mut tx = store.write().await?;
        for p in chunk {
            tx.upsert_local_file(&p.file, scan).await.with_context(|| format!("upsert {:?}", p.file.path))?;
        }
        tx.commit().await?;
        let done = (i + 1) * BATCH;
        if done.is_multiple_of(10_000) {
            let rate = u128::try_from(done).unwrap_or(0) * 1000 / started.elapsed().as_millis().max(1);
            eprintln!("synth: {done} tracks written ({rate}/s)");
        }
    }
    let n = planned.len() as u64;
    store.finish_scan(scan, ScanCounts { seen: n, read: n, new: n, gone: 0, errors: 0 }, None).await?;
    eprintln!("synth: done in {:.1} s", started.elapsed().as_secs_f64());
    store.close().await;
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_is_deterministic_sized_and_skewed() {
        let (a, ca) = plan(5_000);
        let (b, _) = plan(5_000);
        assert_eq!(a.len(), 5_000);
        assert_eq!(a[1234].file.path, b[1234].file.path, "same seed, same library");
        // Roughly 10–12 tracks per album and several albums per artist on average.
        assert!((300..700).contains(&ca.albums), "{ca:?}");
        assert!(ca.artists < ca.albums, "{ca:?}");
        assert!(a.iter().any(|p| p.file.tags.album_artists[0].name == "Various Artists"));
        assert!(a.iter().any(|p| p.file.tags.artists.len() == 2));
        assert!(a.iter().any(|p| p.file.tags.title.contains(['é', 'ó', 'ñ', 'ä', 'ö', 'è'])));
    }
}
