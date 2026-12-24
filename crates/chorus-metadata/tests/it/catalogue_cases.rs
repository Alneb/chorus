//! The owner's 25 songs whose ISRC the catalogue lacks (chorus-domain's fixture), through the rule
//! the catalogue pass uses: the same answers as `best_match` alone, and Camel's original album once
//! the book knows the band's members.

use chorus_metadata::aliases::{AliasBook, Relation};
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Source};
use chorus_metadata::normal::{Length, mentions_remaster};
use chorus_metadata::rules::Verdict;
use chorus_metadata::rules::recording::best_recording;
use serde_json::Value;

fn facts(v: &Value) -> Facts {
    let list = |k: &str| -> Vec<String> {
        v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_owned)).collect()
    };
    let albums = list("albums");
    Facts {
        title: v["title"].as_str().map(str::to_owned),
        artists: list("artists"),
        isrcs: v["isrc"].as_str().map(str::to_owned).into_iter().collect(),
        length: v["duration_ms"].as_u64().map(Length::millis),
        // Any album that says "remastered" speaks for the song.
        release_title: albums.iter().find(|a| mentions_remaster(a)).or(albums.first()).cloned(),
        ..Facts::default()
    }
}

/// `library ISRC → (linked to, or asked about)`.
fn run(book: &AliasBook) -> Vec<(String, Option<(String, bool)>)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../chorus-domain/tests/fixtures/catalogue-link-cases.jsonl");
    let raw = std::fs::read_to_string(path).expect("the fixture");
    raw.lines()
        .map(|line| {
            let case: Value = serde_json::from_str(line).expect("a JSON object per line");
            let ours = facts(&case["library"]);
            let records: Vec<Record> = case["candidates"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(i, c)| Record {
                    reference: RecordRef::new(Source::Catalogue, RecordKind::Track, i.to_string()).unwrap(),
                    facts: facts(c),
                    tracks: vec![],
                    stated: vec![],
                    related: vec![],
                    payload: String::new(),
                })
                .collect();
            let found = best_recording(&ours, &records, book);
            let found = found.filter(|(_, v, _)| *v != Verdict::Distinct).map(|(i, v, _)| {
                (records[i].facts.isrcs.first().cloned().unwrap_or_default(), matches!(v, Verdict::Merge { .. }))
            });
            (ours.isrcs[0].clone(), found)
        })
        .collect()
}

fn of(all: &[(String, Option<(String, bool)>)], isrc: &str) -> Option<(String, bool)> {
    all.iter().find(|(i, _)| i == isrc).expect("a case").1.clone()
}

#[test]
fn the_remaster_rule_holds_for_the_catalogue() {
    let got = run(&AliasBook::default());
    assert_eq!(got.len(), 25);
    let count = |sure| got.iter().filter(|(_, f)| f.as_ref().is_some_and(|(_, s)| *s == sure)).count();
    assert_eq!((count(true), count(false)), (5, 2), "King Crimson's four and Camel; Jethro Tull and a re-upload ask");
    assert_eq!(of(&got, "GBCTX9900191"), Some(("GBCTX1400800".into(), true)));
    assert_eq!(of(&got, "GBCTX9900195"), None, "another edit, 40 s longer");
}

/// The owner's rule (session 016): credits with extra names agree only through membership.
#[test]
fn band_members_make_camels_own_album_comparable() {
    let mut book = AliasBook::default();
    for member in ["Andrew Latimer", "Andy Ward", "Peter Bardens", "Doug Ferguson", "Richard Sinclair", "Mel Collins"] {
        book.add(member, "Camel", Relation::BandMember, Source::MusicBrainz).unwrap();
    }
    let (before, after) = (run(&AliasBook::default()), run(&book));
    for (a, b) in before.iter().zip(&after).filter(|(a, _)| a.0 != "FR6V80444766") {
        assert_eq!(a, b, "only Camel changes");
    }
    assert!(of(&after, "FR6V80444766").is_some());
}

/// The same recording on a better known compilation comes first there; ours is on the album.
#[test]
fn the_copy_on_our_album_is_taken_before_a_better_known_one() {
    let on = |id: &str, album: &str| Record {
        reference: RecordRef::new(Source::Catalogue, RecordKind::Track, id).unwrap(),
        facts: Facts {
            title: Some("Dixie Chicken".into()),
            artists: vec!["Little Feat".into()],
            length: Some(Length::millis(235_600)),
            release_title: Some(album.into()),
            ..Facts::default()
        },
        tracks: vec![],
        stated: vec![],
        related: vec![],
        payload: String::new(),
    };
    let records = [on("1", "The Best of Little Feat"), on("2", "Dixie Chicken (Deluxe Edition)")];
    let taken = |album: &str| {
        let ours = on("ours", album).facts;
        best_recording(&ours, &records, &AliasBook::default()).map(|(i, ..)| i)
    };
    assert_eq!(taken("Dixie Chicken"), Some(1));
    // On neither: the best known.
    assert_eq!(taken("Sailin' Shoes"), Some(0));
}
