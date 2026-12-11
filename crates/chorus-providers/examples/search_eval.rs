//! Score captured YouTube Music answers against what was wanted (research/19-stream-speed.md §5,
//! DISCOVERY.md §10). Offline: it reads `search_capture`'s files, so ranking changes are
//! re-measured without asking YouTube again.
//!
//! ```text
//! cargo run --release -p chorus-providers --example search_eval -- SAMPLE.jsonl CAPTURES_DIR \
//!     [--out RESULTS.jsonl] [--profile stream|own] [--aliases ALIASES.json] [--labels LABELS.json]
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
//! uploaded it.
//!
//! It reports top-1 and top-3 for the provider's own order and for chorus's ranker
//! (`chorus_domain::stream_match`), with songs whose page has no correct row counted apart
//! ("absent": a fallback-source problem, not ranking), the misses by cause, and the
//! confident-wrong picks (the ranker sure of a wrong row). `--out` writes one line per song
//! (private: the owner's songs; keep it outside the repository).

// A hand-run tool: a bad argument or a broken file stops it with its message.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines, clippy::cast_precision_loss)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use chorus_domain::stream::{RemoteRef, TrackKind};
use chorus_domain::stream_match::{
    self, AliasRelation, AliasSource, Aliases, MatchProfile, Offer, OfferKind, VersionAgreement, Wanted, credit_parts,
    same_artist_with, same_title, upload_names,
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
}

/// How the judge reads the evidence.
struct Judge {
    profile: MatchProfile,
    aliases: Aliases,
    video_sourced: std::collections::HashSet<u64>,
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
        kind: if matches!(h.target, RemoteRef::Track { kind: TrackKind::Song, .. }) {
            OfferKind::Song
        } else {
            OfferKind::Video
        },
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
}

fn pct(a: usize, b: usize) -> String {
    if b == 0 { "-".into() } else { format!("{:.1} %", 100.0 * a as f64 / b as f64) }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let sample = PathBuf::from(args.next().expect("SAMPLE.jsonl"));
    let captures = PathBuf::from(args.next().expect("CAPTURES_DIR"));
    let mut out = None;
    let (mut profile, mut aliases, mut video_sourced) =
        (MatchProfile::Stream, Aliases::default(), std::collections::HashSet::new());
    while let Some(k) = args.next() {
        match k.as_str() {
            "--out" => out = Some(PathBuf::from(args.next().expect("FILE"))),
            "--profile" => {
                profile = match args.next().expect("stream|own").as_str() {
                    "stream" => MatchProfile::Stream,
                    "own" => MatchProfile::Own,
                    other => panic!("unknown profile {other}"),
                }
            }
            "--aliases" => aliases = load_aliases(&PathBuf::from(args.next().expect("FILE"))),
            "--labels" => {
                let v: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(args.next().expect("FILE")).expect("labels")).expect("JSON");
                video_sourced =
                    v["video_sourced"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_u64).collect();
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let j = Judge { profile, aliases, video_sourced };
    println!(
        "profile: {profile:?}; aliases: {}; songs labelled video-sourced: {}",
        if j.aliases.is_empty() { "none" } else { "loaded" },
        j.video_sourced.len()
    );
    let mut per_song = String::new();
    let (mut base, mut ranked) = (Tally::default(), Tally::default());
    let (mut missing, mut parser_rows, mut parser_same) = (0usize, 0usize, 0usize);
    let (mut no_sure, mut videos_used): (Vec<u64>, usize) = (Vec::new(), 0);
    for line in std::fs::read_to_string(&sample).expect("the sample").lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).expect("a JSON line");
        let s = Song {
            n: v["n"].as_u64().expect("n"),
            artist: v["artist"].as_str().unwrap_or("").to_owned(),
            title: v["title"].as_str().unwrap_or("").to_owned(),
            album: v["album"].as_str().map(str::to_owned),
            duration_ms: v["duration_s"].as_u64().expect("duration_s") * 1000,
        };
        let Ok(raw) = std::fs::read(captures.join(format!("{}.json", s.n))) else {
            missing += 1;
            continue;
        };
        let items: Vec<Item> = serde_json::from_slice(&raw).expect("captured rows");
        // The parser check: the native rows against ytmusicapi's, where both were captured.
        if let Ok(side) = std::fs::read(captures.join(format!("{}.sidecar.json", s.n))) {
            let side: Vec<Item> = serde_json::from_slice(&side).expect("sidecar rows");
            // Two requests may order rows differently: rows are paired by id.
            for a in &items {
                let Some(b) = side.iter().find(|b| b.id == a.id) else { continue };
                parser_rows += 1;
                let same = a.id == b.id
                    && a.title == b.title
                    && a.duration_s == b.duration_s
                    && a.album.as_ref().map(|x| &x.name) == b.album.as_ref().map(|x| &x.name)
                    && a.artists.iter().map(|x| &x.name).eq(b.artists.iter().map(|x| &x.name));
                parser_same += usize::from(same);
            }
        }
        let mut hits = hits_from_items(chorus_domain::stream::ProviderId::YtMusic, &items);
        // The fallback: when no song row is sure, the videos page is asked too (if captured).
        let want0 =
            Wanted { title: &s.title, artist: &s.artist, album: s.album.as_deref(), duration_ms: Some(s.duration_ms) };
        let sure_song = hits.iter().any(|h| stream_match::score_with(&want0, &offer(h), &j.aliases).sure(j.profile));
        let mut used_videos = false;
        if !sure_song && let Ok(raw) = std::fs::read(captures.join(format!("{}.videos.json", s.n))) {
            let v: Vec<Item> = serde_json::from_slice(&raw).expect("captured video rows");
            hits.extend(hits_from_items(chorus_domain::stream::ProviderId::YtMusic, &v));
            used_videos = true;
        }
        if !sure_song {
            no_sure.push(s.n);
        }
        videos_used += usize::from(used_videos);
        let want =
            Wanted { title: &s.title, artist: &s.artist, album: s.album.as_deref(), duration_ms: Some(s.duration_ms) };
        let offers: Vec<Offer<'_>> = hits.iter().map(offer).collect();
        let order_base: Vec<usize> = (0..hits.len()).collect();
        let scored = stream_match::rank_with(&want, &offers, &j.aliases);
        let order_ranked: Vec<usize> = scored.iter().map(|(i, _)| *i).collect();
        let fails: Vec<Vec<Fail>> = hits.iter().map(|h| judge(&j, &s, h, true)).collect();
        let close: Vec<bool> = hits.iter().map(|h| judge(&j, &s, h, false).is_empty()).collect();
        let any_correct = fails.iter().any(Vec::is_empty);
        // The nearest length among rows right on everything else (for choosing the tolerance).
        let nearest_ms = (0..hits.len())
            .filter(|&i| fails[i].iter().all(|f| *f == Fail::Length))
            .filter_map(|i| hits[i].duration_ms.map(|d| d.abs_diff(s.duration_ms)))
            .min();
        let mut song_line = serde_json::json!({"n": s.n, "rows": hits.len(), "absent": !any_correct,
            "want_ms": s.duration_ms, "nearest_ms": nearest_ms});
        for (name, order, t) in [("provider", &order_base, &mut base), ("chorus", &order_ranked, &mut ranked)] {
            t.songs += 1;
            let top1_ok = order.first().is_some_and(|&i| fails[i].is_empty());
            t.top1_upload += usize::from(top1_ok && order.first().is_some_and(|&i| is_video(&hits[i])));
            let top3_ok = order.iter().take(3).any(|&i| fails[i].is_empty());
            t.top1 += usize::from(top1_ok);
            t.top3 += usize::from(top3_ok);
            t.top1_close += usize::from(order.first().is_some_and(|&i| close[i]));
            if !any_correct {
                t.absent += 1;
                // The nearest row: the fewest failures (provider order breaks ties).
                let why = (0..hits.len()).min_by_key(|&i| fails[i].len()).map_or_else(
                    || "no rows at all".to_owned(),
                    |i| fails[i].iter().map(|f| f.cause()).collect::<Vec<_>>().join(" + "),
                );
                *t.absent_why.entry(why).or_default() += 1;
            } else if !top1_ok {
                let cause = order.first().and_then(|&i| fails[i].iter().min().copied()).map_or("no rows", Fail::cause);
                *t.misses.entry(cause.to_owned()).or_default() += 1;
            }
            if name == "chorus" {
                let (i, sc) = scored.first().map_or((usize::MAX, None), |(i, sc)| (*i, Some(*sc)));
                let sure = sc.is_some_and(|sc| sc.sure(j.profile));
                if sure && !fails[i].is_empty() {
                    t.confident_wrong += 1;
                }
                t.sure_right += usize::from(sure && fails[i].is_empty());
                song_line["chorus_top1"] = serde_json::json!({
                    "ok": top1_ok, "top3": top3_ok, "sure": sure,
                    "score": sc.map(|x| x.total), "fails": fails.get(i).map(|f| f.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>()),
                    "version": sc.map(|x| x.version == VersionAgreement::Conflicting),
                });
            } else {
                song_line["provider_top1_ok"] = serde_json::json!(top1_ok);
            }
        }
        per_song.push_str(&song_line.to_string());
        per_song.push('\n');
    }
    if let Some(p) = out {
        std::fs::write(p, per_song).expect("the results");
    }
    println!("songs: {}, not captured: {missing}", base.songs);
    println!("no sure song row: {} (videos page added for {videos_used})", no_sure.len());
    if let Ok(p) = std::env::var("EVAL_NO_SURE_OUT") {
        let list: Vec<String> = no_sure.iter().map(u64::to_string).collect();
        std::fs::write(p, list.join(",")).expect("the list");
    }
    if parser_rows > 0 {
        println!(
            "native parser vs ytmusicapi: {parser_same}/{parser_rows} rows present in both identical ({})",
            pct(parser_same, parser_rows)
        );
    }
    println!();
    println!(
        "| order | top-1 | top-3 | top-1 (streaming tolerance) | top-1 of songs present | top-3 of songs present | sure and right | confident-wrong |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    for (name, t) in [("YouTube Music's order", &base), ("chorus's ranker", &ranked)] {
        let present = t.songs - t.absent;
        println!(
            "| {name} | {} | {} | {} | {} | {} | {} | {} |",
            pct(t.top1, t.songs),
            pct(t.top3, t.songs),
            pct(t.top1_close, t.songs),
            pct(t.top1, present),
            pct(t.top3, present),
            if name.starts_with("chorus") { pct(t.sure_right, t.songs) } else { "-".into() },
            if name.starts_with("chorus") { t.confident_wrong.to_string() } else { "-".into() }
        );
    }
    for (name, t) in [("YouTube Music's order", &base), ("chorus's ranker", &ranked)] {
        println!("\n{name}: correct top-1 rows that are videos/uploads: {}", t.top1_upload);
    }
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
    for (name, t) in [("YouTube Music's order", &base), ("chorus's ranker", &ranked)] {
        println!("\ntop-1 misses with a correct row present, {name}:\n| cause | songs |\n|---|---:|");
        for (k, v) in &t.misses {
            println!("| {k} | {v} |");
        }
    }
}

/// `search-eval-aliases.py`'s file as one alias book.
fn load_aliases(path: &std::path::Path) -> Aliases {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).expect("the aliases")).expect("JSON");
    let mut book = Aliases::default();
    let names = |x: &serde_json::Value, k: &str| -> Vec<String> {
        x[k].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)).collect()
    };
    for (artist, ev) in v.as_object().expect("an object") {
        let mb = names(ev, "sources").iter().any(|s| s == "musicbrainz");
        let source = if mb { AliasSource::MusicBrainz } else { AliasSource::ListenBrainz };
        for n in names(ev, "same") {
            book.add(artist, &n, AliasRelation::Same, source);
        }
        for n in names(ev, "member_of").into_iter().chain(names(ev, "members")) {
            book.add(artist, &n, AliasRelation::BandMember, AliasSource::MusicBrainz);
        }
    }
    book
}
