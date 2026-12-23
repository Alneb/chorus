//! The catalogue's text fallback on real cases (DISCOVERY.md §8, research/17 §5).
//!
//! `tests/fixtures/catalogue-link-cases.jsonl` holds every song of the owner's library whose ISRC
//! the Spotify catalogue (popularity ≥ 1 tier) lacks, each with the catalogue tracks by the same
//! artist (name key) within 5 s of its length. It was gathered by
//! `docs/scripts/catalogue-link-cases.py`. This test judges each song's candidates with
//! `identity::best_match`, artists compared by name key, and checks the owner's rule
//! (decisions_owner.md, session 006): when both sides carry different ISRCs, a name + length match
//! merges automatically only with a remaster word in a song or album title; otherwise review.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chorus_domain::guests::Guests;
use chorus_domain::identity::{HeardOn, RecordingFacts, Verdict, best_match};
use chorus_domain::key::NameKey;
use chorus_domain::title::{Title, mentions_remaster};
use serde_json::Value;

/// One side's facts from a fixture object: artists by name key (the catalogue's artist rowids
/// are not chorus ids), no releases (another id space), the remaster word from any title.
fn facts(v: &Value) -> RecordingFacts<NameKey> {
    let strings = |k: &str| -> Vec<String> {
        v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default()
    };
    let title = v["title"].as_str().expect("a title");
    let albums = strings("albums");
    let mut artists: Vec<NameKey> = strings("artists").iter().map(|a| NameKey::artist(a)).collect();
    artists.sort();
    artists.dedup();
    RecordingFacts {
        linked: Vec::new(),
        mbids: vec![],
        isrcs: v["isrc"].as_str().map(|s| vec![s.to_owned()]).unwrap_or_default(),
        artists,
        lead: None,
        guests: Guests::default(),
        title: Title::parse(title),
        duration_ms: v["duration_ms"].as_u64(),
        releases: vec![],
        heard_on: HeardOn::Unknown,
        albums: vec![],
        remastered: mentions_remaster(title) || albums.iter().any(|a| mentions_remaster(a)),
    }
}

/// What the fallback decides for one library song.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// Linked automatically to the catalogue track with this ISRC.
    Merge(String),
    /// A review item pairing the song with this catalogue track.
    Review(String),
    /// No candidate is the same recording: the song stays unlinked.
    None,
}

fn outcomes() -> BTreeMap<String, Outcome> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/catalogue-link-cases.jsonl");
    let raw = std::fs::read_to_string(path).expect("read the fixture");
    let mut out = BTreeMap::new();
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).expect("a JSON object per line");
        let song = facts(&case["library"]);
        let candidates: Vec<Value> = case["candidates"].as_array().cloned().unwrap_or_default();
        let facts: Vec<_> = candidates.iter().map(facts).collect();
        let isrc_of = |i: usize| candidates[i]["isrc"].as_str().unwrap_or("").to_owned();
        let outcome = match best_match(&song, &facts) {
            Some((i, Verdict::Merge { .. }, _)) => Outcome::Merge(isrc_of(i)),
            Some((i, Verdict::Review { .. }, _)) => Outcome::Review(isrc_of(i)),
            Some((_, Verdict::Distinct, _)) | None => Outcome::None,
        };
        out.insert(case["library"]["isrc"].as_str().expect("a library ISRC").to_owned(), outcome);
    }
    out
}

#[test]
fn library_songs_missing_by_isrc_follow_the_remaster_rule() {
    let got = outcomes();
    assert_eq!(got.len(), 25, "the 25 library ISRCs the ≥ 1 catalogue lacks (research/17 §5)");
    let merge = |s: &str| Outcome::Merge(s.into());
    let review = |s: &str| Outcome::Review(s.into());
    // King Crimson: the library's 1999 remasters vs Spotify's 2014 "Expanded & Remastered Original
    // Album Mix", within 2 s: a remaster word in an album title, so they merge.
    for (lib, cat) in [
        ("GBCTX9900191", "GBCTX1400800"),
        ("GBCTX9900192", "GBCTX1400801"),
        ("GBCTX9900193", "GBCTX1400802"),
        ("GBCTX9900194", "GBCTX1400803"),
    ] {
        assert_eq!(got[lib], merge(cat), "{lib}");
    }
    // The title track is 40 s longer on Spotify (another edit): no candidate.
    assert_eq!(got["GBCTX9900195"], Outcome::None);
    // Jethro Tull "Thick as a Brick (Part 1)": the compilation's copy is 4 s shorter, no remaster
    // word on "Rock Sinfónico": ask. ("(Pt. I)" on the original album is another core.)
    assert_eq!(got["GBAYK1200121"], review("GBAYK9700043"));
    // Camel "Echoes" (a French reissue): the 1989 remaster on a Chameleon compilation is 0.9 s
    // away with "Remastered 1989" in its title, so it merges. The original album's copy at 0 ms
    // credits the four band members, not "Camel" alone: different artists, never compared.
    assert_eq!(got["FR6V80444766"], merge("QZPLR2362423"), "Camel, Echoes");
    // Same length, different ISRCs, no remaster word anywhere (a re-upload): ask.
    assert_eq!(got["AEA0D1994705"], review("QZFZ32359752"), "Adriian");
    // Everything else (Wet Leg's new album, Angine de Poitrine, a 5 s interlude) is not in the
    // tier under any ISRC: the artist's other songs near that length are different songs.
    let rest: Vec<_> = got.iter().filter(|(_, o)| **o != Outcome::None).map(|(k, _)| k.as_str()).collect();
    assert_eq!(rest.len(), 7, "only the cases above link or ask: {rest:?}");
}
