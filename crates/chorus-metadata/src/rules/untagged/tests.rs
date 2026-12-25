use std::path::Path;

use super::*;
use crate::lookup::RelatedRecord;
use crate::model::{RecordRef, Share};
use crate::normal::PartialDate;

const LONG: Length = Length::millis(309_000);

fn read(path: &str) -> Vec<Reading> {
    readings(Path::new(path), &Tagged::default())
}

/// Artist, album, title, number of the first reading.
fn first(path: &str) -> (String, String, String, Option<u32>) {
    let r = read(path).remove(0);
    (r.artist.unwrap_or_default(), r.album.unwrap_or_default(), r.title, r.track)
}

fn expect(artist: &str, album: &str, title: &str, track: Option<u32>) -> (String, String, String, Option<u32>) {
    (artist.into(), album.into(), title.into(), track)
}

fn record(source: Source, id: &str, (title, artists): (&str, &[&str]), albums: &[&str]) -> Record {
    let kind = if source == Source::MusicBrainz { RecordKind::Recording } else { RecordKind::Track };
    let related = albums.iter().map(|a| RelatedRecord {
        relation: Related::Group,
        reference: RecordRef::new(source, RecordKind::ReleaseGroup, *a).unwrap(),
        name: (*a).to_owned(),
        credited_as: None,
        share: Share::FULL,
    });
    Record {
        reference: RecordRef::new(source, kind, id).unwrap(),
        facts: Facts {
            title: Some(title.into()),
            credit: Some(artists.join(" feat. ")),
            artists: artists.iter().map(|a| (*a).to_owned()).collect(),
            length: Some(LONG),
            ..Facts::default()
        },
        tracks: Vec::new(),
        stated: Vec::new(),
        related: related.collect(),
        payload: String::new(),
    }
}

/// The catalogue's track of an album.
fn track(id: &str, song: (&str, &[&str]), album: &str, (year, number): (i32, u32)) -> Record {
    let mut r = record(Source::Catalogue, id, song, &[album]);
    r.facts.release_title = Some(album.into());
    r.facts.date = PartialDate::year_only(year);
    r.facts.track_position = Some(number);
    r.facts.disc = Some(1);
    r
}

fn told(readings: &[Reading], records: Vec<Record>) -> Vec<Answer> {
    let book = AliasBook::default();
    records.into_iter().filter_map(|r| readings.iter().find_map(|n| named(n, LONG, r.clone(), &book))).collect()
}

fn together(readings: &[Reading], answers: &[Answer]) -> Option<Identified> {
    combine(readings, answers, &[], &AliasBook::default())
}

fn value(found: &Identified, field: TagField) -> Option<String> {
    found.tags.iter().find(|t| t.field == field).map(|t| t.values.join("; "))
}

fn sounds(score: f64, id: &str, song: (&str, &[&str])) -> Heard {
    Heard { record: record(Source::MusicBrainz, id, song, &[]), score }
}

#[test]
fn a_path_is_read_as_people_write_them() {
    let song = |track| expect("Kate Bush", "Hounds of Love", "Cloudbusting", track);
    for (path, wanted) in [
        ("Kate Bush/Hounds of Love/05 - Cloudbusting.flac", song(Some(5))),
        ("Kate Bush/1985 - Hounds of Love [FLAC]/05. Cloudbusting.flac", song(Some(5))),
        ("Kate Bush/Hounds of Love (1985)/Cloudbusting.flac", song(None)),
        ("Kate_Bush/(1985) Hounds of Love/05_Cloudbusting.flac", song(Some(5))),
        ("Kate Bush - Hounds of Love (1985)/05 Cloudbusting.flac", song(Some(5))),
        ("Downloads/Kate Bush - Hounds of Love - 05 - Cloudbusting.flac", song(Some(5))),
        ("Kate Bush - Hounds of Love - 05 Cloudbusting.flac", song(Some(5))),
        ("Kate Bush/Hounds of Love/05 - Kate Bush - Cloudbusting.flac", song(Some(5))),
        ("Music/Kate Bush - Cloudbusting.flac", expect("Kate Bush", "", "Cloudbusting", None)),
        ("Cloudbusting.flac", expect("", "", "Cloudbusting", None)),
        ("YTMusic/Cloudbusting.opus", expect("", "", "Cloudbusting", None)),
        ("CDs/Hounds of Love/05 Cloudbusting.flac", expect("", "Hounds of Love", "Cloudbusting", Some(5))),
        ("Bandcamp Streams/Kate Bush/Hounds of Love/05 Cloudbusting.opus", song(Some(5))),
        ("Kate Bush - Cloudbusting [dQw4w9WgXcQ].opus", expect("Kate Bush", "", "Cloudbusting", None)),
        ("Kate Bush/Hounds of Love/B2 - Cloudbusting.flac", song(None)),
    ] {
        assert_eq!(first(path), wanted, "{path}");
    }
    let disc = read("Kate Bush/Hounds of Love/CD 2/05 Cloudbusting.flac").remove(0);
    assert_eq!((disc.disc, disc.track, disc.album.as_deref()), (Some(2), Some(5), Some("Hounds of Love")));
    let both = read("Kate Bush/Hounds of Love/2-05 Cloudbusting.flac").remove(0);
    assert_eq!((both.disc, both.track, both.title.as_str()), (Some(2), Some(5), "Cloudbusting"));
}

#[test]
fn a_number_or_a_dash_that_may_be_the_titles_own_is_read_both_ways() {
    let titles = |path: &str| read(path).into_iter().map(|r| r.title).collect::<Vec<_>>();
    assert_eq!(titles("Nena/99 Luftballons.mp3"), ["Luftballons", "99 Luftballons"]);
    assert_eq!(titles("Nena/Nena/03 Kino.mp3"), ["Kino"]);
    assert_eq!(titles("Nena/B2 Kino.mp3"), ["Kino", "B2 Kino"]);
    for words in ["Kino [Anniversary]", "Kino [Radio-Edits]", "Kino [Remaster-09]"] {
        assert_eq!(titles(&format!("Nena/{words}.mp3")), [words], "no video's id");
    }
    let live = read("Burial/Untrue/Archangel - Live.mp3");
    let as_read: Vec<_> = live.iter().map(|r| (r.artist.as_deref().unwrap(), r.title.as_str())).collect();
    assert_eq!(as_read, [("Archangel", "Live"), ("Burial", "Archangel - Live")]);
    assert!(read("Old stuff/song.mp3")[0].unsure, "a folder that may be anything");
}

#[test]
fn a_name_written_title_first_is_asked_about_too() {
    let people = |path: &str| read(path).into_iter().map(|r| (r.artist.unwrap(), r.title)).collect::<Vec<_>>();
    let pair = |artist: &str, title: &str| (artist.to_owned(), title.to_owned());
    let both = [pair("Cloudbusting", "Kate Bush"), pair("Kate Bush", "Cloudbusting")];
    assert_eq!(people("Cloudbusting - Kate Bush.mp3"), both);
    for path in ["Old stuff/Cloudbusting - Kate Bush.mp3", "Cloudbusting - Kate Bush (Official Video).mp3"] {
        assert_eq!(people(path)[1], both[1], "{path}");
        let names = read(path);
        let answers = told(&names, vec![record(Source::MusicBrainz, "mb", ("Cloudbusting", &["Kate Bush"]), &[])]);
        let found = together(&names, &answers).unwrap();
        assert_eq!(value(&found, TagField::Artist).as_deref(), Some("Kate Bush"), "{path}");
    }
    let known = [pair("Kate Bush", "Cloudbusting")];
    assert_eq!(people("Kate Bush/Kate Bush - Cloudbusting.mp3"), known, "its folder says who it is");
    let turned = people("Kate Bush/Hounds of Love/Cloudbusting - Kate Bush.mp3");
    assert!(turned.contains(&known[0]), "its folder says it too: {turned:?}");
    assert_eq!(people("Kate Bush - Track 03.mp3"), [pair("Kate Bush", "Track 03")], "that is no artist");
}

#[test]
fn what_a_download_adds_to_a_name_is_left_out() {
    for name in [
        "Archangel (1)",
        "Archangel (320 kbps)",
        "Archangel [320kbps] (2)",
        "Archangel_(128k)",
        "Archangel-dQw4w9WgXcQ",
        "Archangel [dQw4w9WgXcQ] (1)",
        "Archangel [FLAC]",
    ] {
        assert_eq!(
            first(&format!("Burial/Untrue/{name}.mp3")),
            expect("Burial", "Untrue", "Archangel", None),
            "{name}"
        );
    }
    for name in ["Archangel (Part 1)", "Archangel (1999)", "Archangel (Live)", "Archangel-Instrumental"] {
        assert_eq!(first(&format!("Burial/Untrue/{name}.mp3")).2, name);
    }
}

#[test]
fn a_dash_without_spaces_may_stand_between_two_names() {
    let by = |path: &str| read(path).into_iter().map(|r| (r.artist.unwrap_or_default(), r.title)).collect::<Vec<_>>();
    let pair = |a: &str, t: &str| (a.to_owned(), t.to_owned());
    assert!(by("Downloads/Kate_Bush-Cloudbusting.mp3").contains(&pair("Kate Bush", "Cloudbusting")));
    assert_eq!(by("Downloads/Anti-Hero.mp3"), [pair("", "Anti-Hero")]);
    assert_eq!(by("Kate Bush/Hounds of Love/Sing-Along Song.mp3"), [pair("Kate Bush", "Sing-Along Song")]);
}

#[test]
fn a_title_that_says_nothing_asks_nothing() {
    for path in ["Ana/Mar/Track 03.mp3", "Ana/Mar/03.mp3", "Ana/Mar/Pista 1.mp3", "Ana/Mar/Unknown.mp3"] {
        assert!(read(path).iter().all(|r| r.facts(LONG).is_none()), "{path}");
    }
    let tagged = Tagged { title: Some("Cloudbusting".into()), ..Tagged::default() };
    let by_tag = readings(Path::new("Kate Bush/Hounds of Love/Track 05.mp3"), &tagged);
    assert_eq!(by_tag[0].facts(LONG).unwrap().title.as_deref(), Some("Cloudbusting"));
}

#[test]
fn with_the_artist_in_its_tags_only_the_title_is_read_from_the_path() {
    let of = |path: &str, artist: &str| {
        let tagged = Tagged { artist: Some(artist.into()), ..Tagged::default() };
        let all = readings(Path::new(path), &tagged);
        assert!(all.iter().all(|r| r.artist.as_deref() == Some(artist) && !r.unsure), "{path}: {all:?}");
        all.into_iter().map(|r| r.title).collect::<Vec<_>>()
    };
    assert_eq!(of("Old stuff/05 - Cloudbusting.mp3", "Kate Bush"), ["Cloudbusting"]);
    assert_eq!(of("Kate Bush - Cloudbusting.mp3", "Kate Bush"), ["Cloudbusting"]);
    assert_eq!(of("Mix/Archangel - Live.mp3", "Burial"), ["Archangel - Live"], "no artist called Archangel");
    assert_eq!(of("Mix/Ana - Mar.mp3", "Ana & Luis"), ["Mar"]);
    let tagged = Tagged { artist: Some("Kate Bush".into()), ..Tagged::default() };
    let all = readings(Path::new("Kate Bush - Hounds of Love - 05 - Cloudbusting.mp3"), &tagged);
    assert_eq!(
        (all[0].album.as_deref(), all[0].track, all[0].title.as_str()),
        (Some("Hounds of Love"), Some(5), "Cloudbusting")
    );
}

#[test]
fn what_a_program_writes_when_it_knows_nothing_is_no_tag() {
    let blank = |field, value: &str| is_blank(field, &[value.to_owned()]);
    assert!(is_blank(TagField::Title, &[]));
    assert!(blank(TagField::Title, "Track 03") && blank(TagField::Artist, "Unknown Artist"));
    assert!(blank(TagField::Album, "Unknown album") && blank(TagField::Date, " "));
    assert!(!blank(TagField::Title, "Cloudbusting") && !blank(TagField::Album, "Untrue"));
}

#[test]
fn each_field_comes_from_the_first_source_that_has_it() {
    let names = read("Kate Bush/hounds of love/05 - cloudbusting.flac");
    let mut mb =
        record(Source::MusicBrainz, "mb", ("Cloudbusting", &["Kate Bush"]), &["The Whole Story", "Hounds of Love"]);
    mb.facts.isrcs = vec!["GBAYE8500109".into()];
    let mut theirs = track("cat", ("Cloudbusting", &["Kate Bush"]), "Hounds Of Love", (1985, 5));
    theirs.facts.isrcs = vec!["GBAYE8500109".into()];
    let found = together(&names, &told(&names, vec![theirs, mb])).unwrap();
    for (field, wanted) in [
        (TagField::Title, "Cloudbusting"),
        (TagField::Artist, "Kate Bush"),
        (TagField::Album, "Hounds of Love"),
        (TagField::AlbumArtist, "Kate Bush"),
        (TagField::Date, "1985"),
        (TagField::TrackNumber, "5"),
        (TagField::DiscNumber, "1"),
        (TagField::Isrc, "GBAYE8500109"),
        (TagField::RecordingMbid, "mb"),
    ] {
        assert_eq!(value(&found, field).as_deref(), Some(wanted), "{field}");
    }
    let claims = found.evidence.iter().filter(|e| matches!(e, Evidence::Claim { .. })).count();
    assert_eq!(claims, 2, "both are named: {:?}", found.evidence);
}

#[test]
fn what_is_doubtful_is_left_out() {
    let names = read("Kate Bush/Hounds of Love/05 - Cloudbusting.flac");
    let song = ("Cloudbusting", &["Kate Bush"][..]);
    let twice = vec![
        record(Source::MusicBrainz, "one", song, &[]),
        record(Source::MusicBrainz, "two", song, &[]),
        track("a", song, "Hounds of Love", (1985, 6)),
        track("b", song, "Hounds of Love (Remastered)", (2018, 6)),
    ];
    let found = together(&names, &told(&names, twice)).unwrap();
    for field in [TagField::RecordingMbid, TagField::Isrc, TagField::Date, TagField::TrackNumber] {
        assert_eq!(value(&found, field), None, "{field}");
    }
    // No source has it on the folder's album.
    let elsewhere = vec![record(Source::MusicBrainz, "one", song, &["The Whole Story"])];
    let found = together(&names, &told(&names, elsewhere)).unwrap();
    assert_eq!((value(&found, TagField::Album), value(&found, TagField::TrackNumber)), (None, None));
}

#[test]
fn a_field_the_file_has_is_never_proposed() {
    let names = read("Kate Bush/Hounds of Love/05 - Cloudbusting.flac");
    let answers = told(&names, vec![record(Source::MusicBrainz, "mb", ("Cloudbusting", &["Kate Bush"]), &[])]);
    let found = combine(&names, &answers, &[TagField::Title], &AliasBook::default()).unwrap();
    assert_eq!((value(&found, TagField::Title), value(&found, TagField::Artist).as_deref()), (None, Some("Kate Bush")));
}

#[test]
fn another_length_version_or_artist_is_no_answer() {
    let names = read("Kate Bush/Hounds of Love/05 - Cloudbusting.flac");
    let mut longer = record(Source::MusicBrainz, "mb", ("Cloudbusting", &["Kate Bush"]), &[]);
    longer.facts.length = Some(Length::millis(400_000));
    let live = record(Source::MusicBrainz, "mb", ("Cloudbusting (live)", &["Kate Bush"]), &[]);
    let cover = record(Source::MusicBrainz, "mb", ("Cloudbusting", &["Gemma Hayes"]), &[]);
    assert_eq!(told(&names, vec![longer, live, cover]).len(), 0);
    assert_eq!(together(&names, &[]), None);
}

#[test]
fn two_people_written_as_one_name_are_who_the_source_says() {
    let mut both = record(Source::MusicBrainz, "mb", ("Cloudbusting", &["Ana", "Luis"]), &[]);
    both.facts.credit = Some("Ana & Luis".into());
    let names = read("Ana & Luis - Cloudbusting.mp3");
    let found = together(&names, &told(&names, vec![both])).unwrap();
    assert_eq!(value(&found, TagField::Artist).as_deref(), Some("Ana & Luis"));
    assert_eq!(value(&found, TagField::Artists).as_deref(), Some("Ana; Luis"));
}

#[test]
fn sources_that_name_two_songs_propose_nothing() {
    // "Archangel - Live" read as two songs, and both exist.
    let names = read("Burial/Untrue/Archangel - Live.mp3");
    let answers = told(
        &names,
        vec![
            record(Source::MusicBrainz, "one", ("Live", &["Archangel"]), &[]),
            track("two", ("Archangel - Live", &["Burial"]), "Untrue", (2007, 2)),
        ],
    );
    assert_eq!(answers.len(), 2);
    assert_eq!(together(&names, &answers), None);
}

#[test]
fn the_sound_counts_where_the_name_agrees_or_says_nothing() {
    let book = AliasBook::default();
    let song = ("Cloudbusting", &["Kate Bush"][..]);
    let hear = |path: &str, answers: Vec<Heard>| heard(&read(path), LONG, answers, &book).len();
    assert_eq!(hear("Cloudbusting.mp3", vec![sounds(0.91, "a", song)]), 1, "the title agrees");
    assert_eq!(hear("Old stuff/Track 03.mp3", vec![sounds(0.97, "a", song)]), 1);
    assert_eq!(hear("Old stuff/Track 03.mp3", vec![sounds(0.91, "a", song)]), 0, "too weak alone");
    assert_eq!(hear("Running Up That Hill.mp3", vec![sounds(0.99, "a", song)]), 0, "its name says another song");
    assert_eq!(hear("Ana/Mar/Track 03.mp3", vec![sounds(0.99, "a", song)]), 0, "its folder says another artist");
    let two = vec![sounds(0.99, "a", song), sounds(0.95, "b", ("Mother Stands for Comfort", &["Kate Bush"]))];
    assert_eq!(hear("Track 03.mp3", two), 0, "two songs sound like it");
    let weak = vec![sounds(0.99, "a", song), sounds(0.4, "b", ("Mother Stands for Comfort", &["Kate Bush"]))];
    assert_eq!(hear("Track 03.mp3", weak), 1, "a weak one doesn't count");
}

#[test]
fn a_track_list_vouches_for_the_name_and_gives_nothing_else() {
    let names = read("Kate Bush/Hounds of Love/05 - Cloudbusting.flac");
    let mut release = record(Source::Discogs, "77", ("Hounds Of Love", &["Kate Bush"]), &[]);
    release.facts.date = PartialDate::year_only(1985);
    release.tracks =
        vec![Facts { title: Some("Cloudbusting".into()), length: Some(Length::seconds(310)), ..Facts::default() }];
    let book = AliasBook::default();
    let answer = witnessed(&names[0], LONG, &release, &book).unwrap();
    let found = together(&names, &[answer]).unwrap();
    assert_eq!(value(&found, TagField::Album).as_deref(), Some("Hounds of Love"), "as the folder writes it");
    assert_eq!(value(&found, TagField::TrackNumber).as_deref(), Some("5"));
    assert_eq!(value(&found, TagField::Date), None, "Discogs' answers aren't kept");
    release.tracks[0].length = None;
    assert_eq!(witnessed(&names[0], LONG, &release, &book), None, "a name alone is not enough");
}
