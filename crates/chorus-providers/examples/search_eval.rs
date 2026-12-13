//! Score captured YouTube Music answers against what was wanted (research/19-stream-speed.md §5,
//! DISCOVERY.md §10). Offline: it reads `search_capture`'s files, so ranking changes are
//! re-measured without asking YouTube again.
//!
//! ```text
//! cargo run --release -p chorus-providers --example search_eval -- SAMPLE.jsonl CAPTURES_DIR \
//!     [--out RESULTS.jsonl] [--profile stream|own] [--aliases ALIASES.json] [--labels LABELS.json] \
//!     [--evidence EVIDENCE.jsonl] [--readings READINGS.json]
//! ```
//!
//! **The judge** is strict and separate from the ranker's weights. A row is *correct* when all
//! four hold:
//! * **title**: `stream_match::same_title`: the title cores are equal (decorations, a
//!   "Composer:" prefix off; Roman movement numbers as digits), or the whole titles are; no edit
//!   distance;
//! * **version**: the typed versions agree (`Unknown` on the row counts as agreeing);
//! * **artist**: `stream_match::same_artist`: one part of the wanted credit equals one part of a
//!   row's credit, or is a whole-word run of it ("Ana Ruiz" in "The Ana Ruiz Quartet");
//! * **length**: within the profile's tolerance (`MatchProfile::length_tolerance_ms`: owning
//!   max(3 s, 1 %), streaming max(6 s, 2.5 %)); "close" is the streaming one.
//!
//! `--aliases` loads `search-eval-aliases.py`'s evidence (MusicBrainz aliases and band
//! membership, ListenBrainz names) into one `stream_match::Aliases`, used by the ranker and the
//! judge alike. `--labels` (`{"video_sourced": [n, …]}`) marks songs the owner first heard as
//! YouTube videos: for them a video row with the right title and length is correct whoever
//! uploaded it, and the ranker is told so (`SongOrigin::Video`: taken for streaming, confirm-first
//! for owning). The aliases and labels reach the ranker through `MatchKnowledge`, the port the
//! metadata crate will implement (DISCOVERY.md §21). `--evidence` writes the stream evidence of
//! every top pick (`StreamObservation`) through an `EvidenceSink`: the dry run of what discovery
//! gives metadata. `--readings` (`{"<isrc>": [{"title", "artist", "album", "duration_ms"}, …]}`) gives
//! the ranker, never the judge, the catalogue's names for the songs whose line carries an `isrc`.
//!
//! It reports top-1 and top-3 for the provider's own order and for chorus's ranker
//! (`chorus_domain::stream_match`), with songs whose page has no correct row counted apart
//! ("absent": a fallback-source problem, not ranking), the misses by cause, and the
//! confident-wrong picks (the ranker sure of a wrong row). `--out` writes one line per song
//! (private: the owner's songs; keep it outside the repository).

#[path = "common/args.rs"]
mod args;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use args::{Res, value};
use chorus_domain::stream::{ProviderId, RemoteRef, TrackKind};
use chorus_domain::stream_evidence::{EvidenceSink, MatchKnowledge, ObservedRow, Reading, StreamObservation};
use chorus_domain::stream_match::{
    self, AliasRelation, AliasSource, Aliases, MatchProfile, NameEvidence, Offer, OfferKind, OwnPermit, Pick,
    SongOrigin, StreamScore, VersionAgreement, Wanted, credit_parts, same_artist_with, same_title, upload_names,
};
use chorus_domain::title::RecordingVersion;
use chorus_providers::extract::protocol::Item;
use chorus_providers::stream::{RemoteHit, hits_from_items};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fail {
    Version,
    Artist,
    Length,
    Title,
}

impl Fail {
    const fn cause(self) -> &'static str {
        match self {
            Self::Version => "wrong version (live, remix, cover, karaoke…)",
            Self::Artist => "wrong artist",
            Self::Length => "duration off",
            Self::Title => "title normalisation",
        }
    }
}

struct Song {
    n: u64,
    artist: String,
    title: String,
    album: Option<String>,
    duration_ms: u64,
    isrc: Option<String>,
}

impl Song {
    fn read(line: &str) -> Res<Self> {
        let v: serde_json::Value = serde_json::from_str(line)?;
        Ok(Self {
            n: v["n"].as_u64().ok_or("a song without its number n")?,
            artist: v["artist"].as_str().unwrap_or("").to_owned(),
            title: v["title"].as_str().unwrap_or("").to_owned(),
            album: v["album"].as_str().map(str::to_owned),
            duration_ms: v["duration_s"].as_u64().ok_or("a song without duration_s")? * 1000,
            isrc: v["isrc"].as_str().map(str::to_owned),
        })
    }

    fn wanted(&self, k: &dyn MatchKnowledge) -> Wanted<'_> {
        Wanted {
            title: &self.title,
            artist: &self.artist,
            album: self.album.as_deref(),
            duration_ms: Some(self.duration_ms),
            origin: k.origin(&self.title, &self.artist),
        }
    }
}

/// How the judge reads the evidence.
struct Judge {
    profile: MatchProfile,
    aliases: Aliases,
    video_sourced: HashSet<u64>,
    /// The (artist, title) of the labelled songs, for `MatchKnowledge::origin`.
    video_titles: HashSet<(String, String)>,
    readings: HashMap<String, Vec<Reading>>,
}

/// The eval's files as the metadata port: the alias book, the labels and the readings.
impl MatchKnowledge for Judge {
    fn names(&self) -> &dyn NameEvidence {
        &self.aliases
    }

    fn readings(&self, isrc: &str) -> Vec<Reading> {
        self.readings.get(isrc).cloned().unwrap_or_default()
    }

    fn origin(&self, title: &str, artist: &str) -> SongOrigin {
        if self.video_titles.contains(&(artist.to_owned(), title.to_owned())) {
            SongOrigin::Video
        } else {
            SongOrigin::Release
        }
    }
}

/// Observations as JSON lines (private: the owner's songs).
#[derive(Default)]
struct JsonlSink {
    lines: String,
}

impl EvidenceSink for JsonlSink {
    fn observe(&mut self, o: StreamObservation) {
        let line = serde_json::json!({
            "provider": o.provider().to_string(), "stream": o.stream.to_string(),
            "external": format!("{:?}", o.external_ref()), "kind": format!("{:?}", o.kind),
            "title": o.title, "artists": o.artists, "album": o.album, "length_ms": o.length_ms,
            "version": format!("{:?}", o.version), "profile": format!("{:?}", o.profile),
            "pick": format!("{:?}", o.pick), "basis": format!("{:?}", o.basis),
        });
        self.lines.push_str(&line.to_string());
        self.lines.push('\n');
    }
}

/// What a row fails, judged strictly; `exact` asks the profile's tolerance, otherwise the
/// streaming one.
fn judge(j: &Judge, s: &Song, h: &RemoteHit, exact: bool) -> Vec<Fail> {
    let mut f = Vec::new();
    let mut credits = h.artists.clone();
    credits.extend(credit_parts(&s.artist));
    credits.extend(s.album.iter().chain(h.album.iter()).cloned());
    if !same_title(&s.title, &h.title, &credits) {
        f.push(Fail::Title);
    }
    let want_v = stream_match::wanted_version(&s.title, s.album.as_deref());
    if !(want_v == h.version || h.version == RecordingVersion::Unknown) {
        f.push(Fail::Version);
    }
    let uploaded =
        is_video(h) && (j.video_sourced.contains(&s.n) || upload_names(&s.artist, s.album.as_deref(), &h.title));
    if !(same_artist_with(&s.artist, &h.artists, &j.aliases) || uploaded) {
        f.push(Fail::Artist);
    }
    let profile = if exact { j.profile } else { MatchProfile::Stream };
    let grace = profile.length_tolerance_ms(s.duration_ms);
    if h.duration_ms.is_none_or(|d| d.abs_diff(s.duration_ms) > grace) {
        f.push(Fail::Length);
    }
    f
}

fn is_video(h: &RemoteHit) -> bool {
    !matches!(h.target, RemoteRef::Track { kind: TrackKind::Song, .. })
}

fn offer(h: &RemoteHit) -> Offer<'_> {
    Offer {
        title: &h.title,
        artists: &h.artists,
        album: h.album.as_deref(),
        duration_ms: h.duration_ms,
        version: h.version,
        kind: if is_video(h) { OfferKind::Video } else { OfferKind::Song },
        plays: h.plays,
    }
}

#[derive(Default)]
struct Tally {
    songs: usize,
    absent: usize,
    top1: usize,
    top3: usize,
    top1_close: usize,
    /// Correct top-1 rows that are videos/uploads (the song isn't on YouTube Music as a song).
    top1_upload: usize,
    misses: BTreeMap<String, usize>,
    absent_why: BTreeMap<String, usize>,
    confident_wrong: usize,
    /// The ranker's top row sure (taken without asking) and correct.
    sure_right: usize,
    /// The top row right, but kept only after the user confirms it (a video-origin own copy).
    confirm_right: usize,
}

/// One song's rows, judged.
struct Judged<'a> {
    hits: &'a [RemoteHit],
    fails: Vec<Vec<Fail>>,
    close: Vec<bool>,
    any_correct: bool,
}

impl Tally {
    /// Count one song in `order`; whether its top row is correct.
    fn add(&mut self, order: &[usize], s: &Judged<'_>) -> bool {
        let ok = |i: &usize| s.fails[*i].is_empty();
        self.songs += 1;
        let top1_ok = order.first().is_some_and(ok);
        self.top1_upload += usize::from(top1_ok && order.first().is_some_and(|&i| is_video(&s.hits[i])));
        self.top1 += usize::from(top1_ok);
        self.top3 += usize::from(order.iter().take(3).any(ok));
        self.top1_close += usize::from(order.first().is_some_and(|&i| s.close[i]));
        if !s.any_correct {
            self.absent += 1;
            // The nearest row: the fewest failures (provider order breaks ties).
            let why = (0..s.hits.len()).min_by_key(|&i| s.fails[i].len()).map_or_else(
                || "no rows at all".to_owned(),
                |i| s.fails[i].iter().map(|f| f.cause()).collect::<Vec<_>>().join(" + "),
            );
            *self.absent_why.entry(why).or_default() += 1;
        } else if !top1_ok {
            let cause = order.first().and_then(|&i| s.fails[i].iter().min().copied()).map_or("no rows", Fail::cause);
            *self.misses.entry(cause.to_owned()).or_default() += 1;
        }
        top1_ok
    }
}

fn pct(a: usize, b: usize) -> String {
    if b == 0 {
        return "-".into();
    }
    let tenths = (1000 * a + b / 2) / b;
    format!("{}.{} %", tenths / 10, tenths % 10)
}

struct Args {
    sample: PathBuf,
    captures: PathBuf,
    out: Option<PathBuf>,
    evidence: Option<PathBuf>,
    judge: Judge,
}

fn args() -> Res<Args> {
    let mut it = std::env::args().skip(1);
    let sample: PathBuf = value(&mut it, "SAMPLE.jsonl")?.into();
    let captures = value(&mut it, "CAPTURES_DIR")?.into();
    let (mut out, mut evidence) = (None, None);
    let mut j = Judge {
        profile: MatchProfile::Stream,
        aliases: Aliases::default(),
        video_sourced: HashSet::new(),
        video_titles: HashSet::new(),
        readings: HashMap::new(),
    };
    while let Some(k) = it.next() {
        match k.as_str() {
            "--out" => out = Some(value(&mut it, "--out FILE")?.into()),
            "--evidence" => evidence = Some(value(&mut it, "--evidence FILE")?.into()),
            "--profile" => {
                j.profile = match value(&mut it, "--profile stream|own")?.as_str() {
                    "stream" => MatchProfile::Stream,
                    "own" => MatchProfile::Own,
                    other => return Err(format!("unknown profile {other}").into()),
                }
            }
            "--aliases" => j.aliases = load_aliases(Path::new(&value(&mut it, "--aliases FILE")?))?,
            "--readings" => j.readings = load_readings(Path::new(&value(&mut it, "--readings FILE")?))?,
            "--labels" => {
                let v: serde_json::Value = serde_json::from_slice(&std::fs::read(value(&mut it, "--labels FILE")?)?)?;
                j.video_sourced =
                    v["video_sourced"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_u64).collect();
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    j.video_titles = labelled_titles(&sample, &j.video_sourced)?;
    Ok(Args { sample, captures, out, evidence, judge: j })
}

fn load_readings(path: &Path) -> Res<HashMap<String, Vec<Reading>>> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let one = |r: &serde_json::Value| {
        Some(Reading {
            title: r["title"].as_str()?.to_owned(),
            artist: r["artist"].as_str()?.to_owned(),
            album: r["album"].as_str().map(str::to_owned),
            duration_ms: r["duration_ms"].as_u64(),
        })
    };
    let by_isrc = v.as_object().ok_or("--readings: not an object")?;
    Ok(by_isrc
        .iter()
        .map(|(isrc, list)| (isrc.clone(), list.as_array().into_iter().flatten().filter_map(one).collect()))
        .collect())
}

/// The whole run's counts.
#[derive(Default)]
struct Run {
    base: Tally,
    ranked: Tally,
    missing: usize,
    parser_rows: usize,
    parser_same: usize,
    no_sure: Vec<u64>,
    videos_used: usize,
    per_song: String,
    evidence: JsonlSink,
}

fn read_items(path: &Path) -> Option<Res<Vec<Item>>> {
    let raw = std::fs::read(path).ok()?;
    Some(serde_json::from_slice(&raw).map_err(Into::into))
}

/// The parser check: native rows against ytmusicapi's, paired by id (two requests may order
/// rows differently). Rows present in both, and how many are identical.
fn parser_check(native: &[Item], side: &[Item]) -> (usize, usize) {
    let pairs = native.iter().filter_map(|a| side.iter().find(|b| b.id == a.id).map(|b| (a, b)));
    pairs.fold((0, 0), |(rows, same), (a, b)| {
        let eq = a.title == b.title
            && a.duration_s == b.duration_s
            && a.album.as_ref().map(|x| &x.name) == b.album.as_ref().map(|x| &x.name)
            && a.artists.iter().map(|x| &x.name).eq(b.artists.iter().map(|x| &x.name));
        (rows + 1, same + usize::from(eq))
    })
}

impl Run {
    /// One song: its pages (the videos page when no song row is sure), judged and counted.
    fn song(&mut self, a: &Args, s: &Song) -> Res {
        let j = &a.judge;
        let page = |suffix: &str| read_items(&a.captures.join(format!("{}{suffix}.json", s.n)));
        let Some(items) = page("") else {
            self.missing += 1;
            return Ok(());
        };
        let items = items?;
        if let Some(side) = page(".sidecar") {
            let (rows, same) = parser_check(&items, &side?);
            self.parser_rows += rows;
            self.parser_same += same;
        }
        let mut hits = hits_from_items(ProviderId::YtMusic, &items);
        let want = s.wanted(j);
        let readings = s.isrc.as_deref().map(|i| j.readings(i)).unwrap_or_default();
        let offers: Vec<Offer<'_>> = hits.iter().map(offer).collect();
        let ranked = stream_match::rank_with(&want, &readings, &offers, j.names());
        let sure_song = ranked.iter().any(|(_, score)| score.sure(j.profile));
        if !sure_song {
            self.no_sure.push(s.n);
            if let Some(videos) = page(".videos") {
                hits.extend(hits_from_items(ProviderId::YtMusic, &videos?));
                self.videos_used += 1;
            }
        }
        let line = self.judge_song(j, s, &readings, &hits);
        self.per_song.push_str(&line.to_string());
        self.per_song.push('\n');
        Ok(())
    }

    fn judge_song(&mut self, j: &Judge, s: &Song, readings: &[Reading], hits: &[RemoteHit]) -> serde_json::Value {
        let offers: Vec<Offer<'_>> = hits.iter().map(offer).collect();
        let scored = stream_match::rank_with(&s.wanted(j), readings, &offers, j.names());
        let fails: Vec<Vec<Fail>> = hits.iter().map(|h| judge(j, s, h, true)).collect();
        let close = hits.iter().map(|h| judge(j, s, h, false).is_empty()).collect();
        let any_correct = fails.iter().any(Vec::is_empty);
        // The nearest length among rows right on everything else (for choosing the tolerance).
        let nearest_ms = (0..hits.len())
            .filter(|&i| fails[i].iter().all(|f| *f == Fail::Length))
            .filter_map(|i| hits[i].duration_ms.map(|d| d.abs_diff(s.duration_ms)))
            .min();
        let judged = Judged { hits, fails, close, any_correct };
        let order_base: Vec<usize> = (0..hits.len()).collect();
        let order_ranked: Vec<usize> = scored.iter().map(|(i, _)| *i).collect();
        let provider_ok = self.base.add(&order_base, &judged);
        let top1_ok = self.ranked.add(&order_ranked, &judged);
        let top3_ok = order_ranked.iter().take(3).any(|&i| judged.fails[i].is_empty());
        let top = scored.first().map(|(i, sc)| (*i, *sc));
        let sure = top.is_some_and(|(_, sc)| sc.sure(j.profile));
        let top_fails = top.map(|(i, _)| &judged.fails[i]);
        let wrong = top_fails.is_some_and(|f| !f.is_empty());
        self.ranked.confident_wrong += usize::from(sure && wrong);
        self.ranked.sure_right += usize::from(sure && !wrong);
        let confirm = top.is_some_and(|(_, sc)| matches!(sc.pick(j.profile), Pick::Confirm(_)));
        self.ranked.confirm_right += usize::from(confirm && !wrong);
        if let Some((i, sc)) = top {
            self.observe(&hits[i], &sc, j.profile);
        }
        serde_json::json!({"n": s.n, "rows": hits.len(), "absent": !any_correct,
            "want_ms": s.duration_ms, "nearest_ms": nearest_ms, "provider_top1_ok": provider_ok,
            "chorus_top1": top1_json(top.map(|(_, sc)| sc), top_fails, top1_ok, top3_ok, sure)})
    }
}

impl Run {
    /// The top pick's stream evidence, and for owning, whether a permit could be granted.
    fn observe(&mut self, h: &RemoteHit, sc: &StreamScore, profile: MatchProfile) {
        let RemoteRef::Track { stream, kind } = &h.target else { return };
        if profile == MatchProfile::Own && OwnPermit::grant(sc, stream.clone(), None).is_none() {
            return;
        }
        let row = ObservedRow {
            stream,
            kind: *kind,
            title: &h.title,
            artists: &h.artists,
            album: h.album.as_deref(),
            length_ms: h.duration_ms,
            version: h.version,
        };
        self.evidence.observe(StreamObservation::of_match(row, sc, profile));
    }
}

fn top1_json(
    sc: Option<StreamScore>,
    fails: Option<&Vec<Fail>>,
    ok: bool,
    top3: bool,
    sure: bool,
) -> serde_json::Value {
    serde_json::json!({
        "ok": ok, "top3": top3, "sure": sure, "score": sc.map(|x| x.total),
        "fails": fails.map(|f| f.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>()),
        "version": sc.map(|x| x.version == VersionAgreement::Conflicting),
    })
}

fn main() -> Res {
    let a = args()?;
    let j = &a.judge;
    println!(
        "profile: {:?}; aliases: {}; readings: {}; songs labelled video-sourced: {}",
        j.profile,
        if j.aliases.is_empty() { "none" } else { "loaded" },
        j.readings.len(),
        j.video_sourced.len()
    );
    let mut run = Run::default();
    for line in std::fs::read_to_string(&a.sample)?.lines().filter(|l| !l.trim().is_empty()) {
        run.song(&a, &Song::read(line)?)?;
    }
    if let Some(p) = &a.out {
        std::fs::write(p, &run.per_song)?;
    }
    if let Some(p) = &a.evidence {
        std::fs::write(p, &run.evidence.lines)?;
    }
    if let Ok(p) = std::env::var("EVAL_NO_SURE_OUT") {
        let list: Vec<String> = run.no_sure.iter().map(u64::to_string).collect();
        std::fs::write(p, list.join(","))?;
    }
    report(&run);
    Ok(())
}

fn report(run: &Run) {
    let (base, ranked) = (&run.base, &run.ranked);
    println!("songs: {}, not captured: {}", base.songs, run.missing);
    println!("no sure song row: {} (videos page added for {})", run.no_sure.len(), run.videos_used);
    if run.parser_rows > 0 {
        println!(
            "native parser vs ytmusicapi: {}/{} rows present in both identical ({})",
            run.parser_same,
            run.parser_rows,
            pct(run.parser_same, run.parser_rows)
        );
    }
    println!();
    println!(
        "| order | top-1 | top-3 | top-1 (streaming tolerance) | top-1 of songs present | top-3 of songs present | sure and right | confident-wrong |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    let orders = [("YouTube Music's order", base), ("chorus's ranker", ranked)];
    for (name, t) in orders {
        let present = t.songs - t.absent;
        let ours = name.starts_with("chorus");
        println!(
            "| {name} | {} | {} | {} | {} | {} | {} | {} |",
            pct(t.top1, t.songs),
            pct(t.top3, t.songs),
            pct(t.top1_close, t.songs),
            pct(t.top1, present),
            pct(t.top3, present),
            if ours { pct(t.sure_right, t.songs) } else { "-".into() },
            if ours { t.confident_wrong.to_string() } else { "-".into() }
        );
    }
    for (name, t) in orders {
        println!("\n{name}: correct top-1 rows that are videos/uploads: {}", t.top1_upload);
    }
    println!(
        "\nchorus's ranker: right top-1 kept only after the user confirms (video-origin own copies): {}",
        ranked.confirm_right
    );
    println!(
        "\nabsent (no correct row on the page): {} of {} ({})",
        ranked.absent,
        ranked.songs,
        pct(ranked.absent, ranked.songs)
    );
    println!("| nearest row fails on | songs |\n|---|---:|");
    for (k, v) in &ranked.absent_why {
        println!("| {k} | {v} |");
    }
    for (name, t) in orders {
        println!("\ntop-1 misses with a correct row present, {name}:\n| cause | songs |\n|---|---:|");
        for (k, v) in &t.misses {
            println!("| {k} | {v} |");
        }
    }
}

/// The (artist, title) of the sample's labelled songs.
fn labelled_titles(sample: &Path, labelled: &HashSet<u64>) -> Res<HashSet<(String, String)>> {
    let mut out = HashSet::new();
    for line in std::fs::read_to_string(sample)?.lines().filter(|l| !l.trim().is_empty()) {
        let s = Song::read(line)?;
        if labelled.contains(&s.n) {
            out.insert((s.artist, s.title));
        }
    }
    Ok(out)
}

/// `search-eval-aliases.py`'s file as one alias book.
fn load_aliases(path: &Path) -> Res<Aliases> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut book = Aliases::default();
    let names = |x: &serde_json::Value, k: &str| -> Vec<String> {
        x[k].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)).collect()
    };
    for (artist, ev) in v.as_object().ok_or("the aliases file: not an object")? {
        let mb = names(ev, "sources").iter().any(|s| s == "musicbrainz");
        let source = if mb { AliasSource::MusicBrainz } else { AliasSource::ListenBrainz };
        for n in names(ev, "same") {
            book.add(artist, &n, AliasRelation::Same, source);
        }
        for n in names(ev, "member_of").into_iter().chain(names(ev, "members")) {
            book.add(artist, &n, AliasRelation::BandMember, AliasSource::MusicBrainz);
        }
    }
    Ok(book)
}
