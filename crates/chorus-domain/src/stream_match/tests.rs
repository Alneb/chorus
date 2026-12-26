//! The matcher's tests: every rule with the real shapes that motivated it (names changed where
//! private).

use super::titles::{soundtrack_head, without_track_number};
use super::*;
use crate::stream_evidence::Reading;

fn offer<'a>(title: &'a str, artists: &'a [String], secs: u64) -> Offer<'a> {
    Offer {
        title,
        artists,
        album: None,
        duration_ms: Some(secs * 1000),
        version: Title::parse(title).version(),
        kind: OfferKind::Song,
    }
}

#[test]
fn the_studio_song_beats_live_karaoke_and_far_lengths() {
    let rh = vec!["Radiohead".to_owned()];
    let karaoke = vec!["The Karaoke Channel".to_owned()];
    let w = Wanted {
        title: "Karma Police",
        artist: "Radiohead",
        album: Some("OK Computer"),
        duration_ms: Some(264_000),
        origin: SongOrigin::Release,
    };
    let offers = [
        offer("Karma Police (Live)", &rh, 270),
        offer("Karma Police", &karaoke, 262),
        offer("Karma Police", &rh, 320),
        offer("Karma Police", &rh, 265),
    ];
    let ranked = rank(&w, &offers);
    assert_eq!(ranked[0].0, 3, "{ranked:?}");
    assert!(ranked[0].1.sure(MatchProfile::Own));
    assert_eq!(score(&w, &offers[0]).version, VersionAgreement::Conflicting);
    assert!(score(&w, &offers[2]).length_conflict);
    assert!(!score(&w, &offers[1]).sure(MatchProfile::Own), "another artist is never sure");
}

#[test]
fn decorations_feats_and_credits_still_match() {
    let dp = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
    let w = Wanted {
        title: "Get Lucky (feat. Pharrell Williams)",
        artist: "Daft Punk feat. Pharrell Williams",
        album: None,
        duration_ms: Some(369_000),
        origin: SongOrigin::Release,
    };
    let s = score(&w, &offer("Get Lucky (feat. Pharrell Williams and Nile Rodgers)", &dp, 369));
    assert!((s.title - 1.0).abs() < f64::EPSILON && (s.artist - 1.0).abs() < f64::EPSILON, "{s:?}");
    assert_eq!(credit_parts("Beyoncé & JAY-Z"), vec!["beyonce and jay z", "beyonce", "jay z"]);
}

#[test]
fn an_unknown_version_is_neutral_and_a_song_beats_a_video() {
    let a = vec!["Portishead".to_owned()];
    let w = Wanted {
        title: "Glory Box",
        artist: "Portishead",
        album: None,
        duration_ms: Some(306_000),
        origin: SongOrigin::Release,
    };
    let mut video = offer("Glory Box", &a, 306);
    video.version = RecordingVersion::Unknown;
    video.kind = OfferKind::Video;
    assert_eq!(score(&w, &video).version, VersionAgreement::Neutral);
    let song = offer("Glory Box", &a, 306);
    assert!(score(&w, &song).total > score(&w, &video).total);
}

#[test]
fn classical_numbering_unicode_dots_and_band_names_compare_equal() {
    let suite = vec!["City Chamber Orchestra".to_owned(), "Ivan Brahmsky".to_owned()];
    assert!(same_title(
        "Suite in D, Op. 12: 4. Allegro, the Bright Morning",
        "Brahmsky: Suite in D, Op. 12: IV. Allegro, the Bright Morning",
        &suite
    ));
    assert!(same_title("A.B Theme", "A\u{30fb}B Theme", &[]));
    assert!(!same_title("I. Mars", "II. Mars", &suite));
    assert_eq!(text_key("I Want You"), "i want you", "a lone I is a word, not a numeral");
    let none = Aliases::default();
    assert!(same_artist_with("Ana Ruiz", &["The Ana Ruiz Quartet".to_owned()], &none));
    assert!(!same_artist_with("Ruiz Ana", &["The Ana Ruiz Quartet".to_owned()], &none));
}

#[test]
fn length_outweighs_the_album_name() {
    let yes = vec!["Kite".to_owned()];
    let w = Wanted {
        title: "Spiral - 2003 Remaster",
        artist: "Kite",
        album: Some("Paper (Deluxe Edition)"),
        duration_ms: Some(510_000),
        origin: SongOrigin::Release,
    };
    let mut near = offer("Spiral (2008 Remaster)", &yes, 511);
    near.album = Some("Best Of");
    let mut same_album = offer("Spiral (2008 Remaster)", &yes, 525);
    same_album.album = Some("Paper");
    assert!(score(&w, &near).total > score(&w, &same_album).total);
}

#[test]
fn lost_slashes_bilingual_titles_credit_groups_and_numbers() {
    let none: Vec<String> = Vec::new();
    assert!(same_title("Go HomeStay Here", "Go Home/Stay Here", &none));
    assert!(same_title("Hoshi (feat. Mika)", "\u{661f} - Hoshi (feat. Mika)", &none));
    let credits = vec!["Ana".to_owned(), "Ben".to_owned(), "Cleo".to_owned()];
    assert!(same_title("Fiesta (Ana, Ben & Cleo) (feat. Cleo)", "Fiesta", &credits));
    assert!(!same_title("Level 3", "Level 1", &none));
    assert!(title_score("Level 3", "Level 1", &none) < 0.5);
    assert_eq!(wanted_version("Song", Some("Night Shift (Live)")), RecordingVersion::Live);
    assert_eq!(wanted_version("Song", Some("Live in Paris")), RecordingVersion::Live);
    assert_eq!(wanted_version("Song", Some("Alive")), RecordingVersion::Original);
    assert_eq!(wanted_version("Song", Some("Live Wire Dreams")), RecordingVersion::Original);
    assert_eq!(wanted_version("A / B - Live at the Town Hall - May 1, 1990", None), RecordingVersion::Live);
    assert!(same_title("Shoujo no Uta", "Shojo no Uta", &none));
    assert!(same_title("Silver Harbour", "The Silver Harbour", &none));
    assert!(same_title("Long Song (Part 2)", "Long Song (Pt. II) [2001 Remaster]", &none));
    assert!(same_title("Open Door (Part Two)", "Open Door, Pt. 2", &none));
    assert!(same_title("Harbour Songs, Vol. 2", "Harbour Songs Volume II", &none));
    assert!(same_title("Die Reise, Teil II", "Die Reise (Teil 2)", &none));
    assert!(!same_title("Harbour Songs, Vol. 2", "Harbour Songs, Vol. 3", &none));
    assert_ne!(text_key("Vol de nuit"), text_key("Volume de nuit"));
    assert!(!same_title("Part 1", "Part 2", &none));
    assert!(same_title("El jard\u{c3}\u{ad}n de luz", "El jard\u{ed}n de Luz", &none));
    assert!(same_title("Garden Suite : 1. Jig: Vivace", "Garden Suite, Op. 29 No. 2, H 118 - 1. Jig: Vivace", &none));
    let album = vec!["The Barn Sessions: Volumes 3 and 4".to_owned()];
    assert!(same_title("Morning Song", "Morning Song (The Barn Sessions Volume 4)", &album));
    assert!(upload_names(
        "Kai Moreno",
        Some("Star Quest - Original Soundtrack"),
        "110 - Night Forest - (Star Quest - Original Soundtrack)"
    ));
    assert!(upload_names("The Lanterns", Some("North"), "The Lanterns - Hidden Track"));
    assert!(!upload_names("Moth", Some("Live Wire Dreams"), "Ember"));
}

/// "Starless - Live" was found as "Epitaph - Live": both have a "Live" behind a dash.
#[test]
fn two_songs_that_share_what_follows_the_dash_are_two() {
    let by = vec!["Kite".to_owned(), "The Harbour Tapes".to_owned()];
    let place = "Live at the Harbour Hall, Tidewater, MO - May 1, 1990";
    let (tide, moss) = (format!("Tide - {place}"), format!("Moss and Stone ({place})"));
    for (want, offer) in [
        ("Tide - Live", "Moss and Stone - Live"),
        ("Tide - movie ver.", "Moss and Stone - movie ver."),
        ("Kite - Tide", "Kite - Moss and Stone"),
        (tide.as_str(), moss.as_str()),
        ("Harbour Suite - I. Allegro", "Harbour Suite - II. Andante"),
    ] {
        assert!(!same_title(want, offer, &by), "{want} / {offer}");
        assert!(title_score(want, offer, &by) < 0.7, "{want} / {offer}: {}", title_score(want, offer, &by));
    }
    assert!(only_ends_alike("Tide - Live", "Moss and Stone (Live)", &by));
    assert!(only_ends_alike(&tide, &moss, &by));
    // One of them is the whole title of the other, or what is beside it is the artist or a decoration.
    for (want, offer) in [
        ("Tide", "Tide - Tangos"),
        ("Tide - Remastered 2012", "Tide - Kite"),
        ("Tide - Live", "Kite - Tide (Live)"),
        ("Kite - Tide (Live)", "Kite - Tide (Live) [Official Video]"),
        (tide.as_str(), "Tide (Live at the Harbour Hall, Tidewater, MO - May 1, 1990)"),
    ] {
        assert!(same_title(want, offer, &by), "{want} / {offer}");
        assert!(!only_ends_alike(want, offer, &by), "{want} / {offer}");
    }
    let (one, other) = ("Suite No. 3 in F: 1. Allegro - Tempo I", "Suite No. 3 in F Major: I. Allegro - Tempo I");
    assert!(!only_ends_alike(one, other, &by), "one movement, numbered in two ways");
}

/// The shapes of soundtrack uploads: the game, the title and "OST" between bars, a track number in front.
#[test]
fn an_uploads_title_is_read_between_its_bars() {
    let album = "Return to Grey Harbour (Original Game Soundtrack)";
    let names = [album.to_owned(), "Kai Moreno".to_owned(), "someone".to_owned()];
    for row in [
        "Return to Grey Harbour | The Tide | OST | someone",
        "034 - The Tide | Return to Grey Harbour HQ OST",
        "|Kai Moreno| The Tide",
        "Return to Grey Harbour \u{ff5c} The Tide",
    ] {
        assert!(same_title("The Tide", row, &names), "{row}");
    }
    // The title theme is called like the game, which every row of it names.
    assert!(!same_title("Return to Grey Harbour", "Return to Grey Harbour | The Tide | OST", &names));
    // Another take says so of the whole row.
    assert!(!same_title("The Tide", "Return to Grey Harbour | The Tide | Piano Cover", &names));
    assert!(!same_title("The Tide", "Return to Grey Harbour | High Tide | OST", &names));

    let is_it = |title: &str, want: &str, secs| {
        let channel = vec!["someone".to_owned()];
        let mut o = offer(title, &channel, secs);
        o.kind = OfferKind::Video;
        let w = Wanted {
            title: want,
            artist: "Kai Moreno",
            album: Some(album),
            duration_ms: Some(132_000),
            origin: SongOrigin::Release,
        };
        score(&w, &o).pick(MatchProfile::Own) == Pick::Confirm(ConfirmWhy::Upload)
    };
    assert!(is_it("Return to Grey Harbour | The Tide | OST | someone", "The Tide", 132));
    assert!(!is_it("Return to Grey Harbour | The Tide | OST | someone", "The Tide", 139), "another length");
    assert!(!is_it("Return to Grey Harbour | The Tide | OST", "Return to Grey Harbour", 132));
    assert!(!is_it("Some Other Game | The Tide | OST", "The Tide", 132), "neither the artist nor the game");
}

#[test]
fn a_soundtrack_is_named_by_its_work() {
    for album in [
        "Star Quest (Original Game Soundtrack)",
        "Star Quest [OST]",
        "Star Quest - Original Soundtrack",
        "Star Quest OST",
        "Star Quest Original Motion Picture Score",
        "Star Quest",
    ] {
        assert_eq!(work_key(album), "star quest", "{album}");
        assert!(upload_names("Kai Moreno", Some(album), "Star Quest - Night Forest"), "{album}");
    }
    assert_eq!(work_key("Original Soundtrack"), "original soundtrack");
    assert_eq!(work_key("Soundtrack"), "soundtrack");
}

#[test]
fn a_group_of_the_albums_words_is_no_part_of_the_title() {
    let album = ["The Lakeside Barn Sessions: Volumes 1 and 2".to_owned()];
    assert!(same_title("Morning Song", "Morning Song (Lakeside Barn Sessions Volume 1)", &album));
    assert!(!same_title("Morning Song", "Morning Song (Lakeside Barn Sessions Volume 3)", &["Volume 1".to_owned()]));
    assert!(!same_title("Morning Song", "Morning Song (Volume 2)", &album), "two words say too little");
}

/// A fan upload (a video, the artist only named in its title) with every field exact.
fn upload(title: &str, channel: &str, secs: u64) -> (Vec<String>, String, u64) {
    (vec![channel.to_owned()], title.to_owned(), secs)
}

#[test]
fn an_exact_fan_upload_waits_for_a_person() {
    let w = Wanted {
        title: "Night Forest",
        artist: "Kai Moreno",
        album: Some("Star Quest"),
        duration_ms: Some(102_000),
        origin: SongOrigin::Release,
    };
    let (ch, t, secs) = upload("Kai Moreno - Night Forest", "someone", 103);
    let mut o = offer(&t, &ch, secs);
    o.kind = OfferKind::Video;
    let s = score(&w, &o);
    assert!(s.basis == ArtistBasis::NamedInTitle && s.exact, "{s:?}");
    for profile in [MatchProfile::Own, MatchProfile::Stream] {
        assert_eq!(s.pick(profile), Pick::Confirm(ConfirmWhy::Upload), "{s:?}");
    }
    assert!(may_be_guessed(&o, &s));
    // The same of the artist's own channel is sure, and of an account that proves nothing isn't.
    let own = vec!["KaiMorenoVEVO".to_owned()];
    assert!(score(&w, &Offer { artists: &own, ..o }).sure(MatchProfile::Stream));
    let named = vec!["Kai Moreno".to_owned()];
    let cloud = Offer { artists: &named, title: "Night Forest", kind: OfferKind::Upload, ..o };
    assert_eq!(score(&w, &cloud).pick(MatchProfile::Stream), Pick::Confirm(ConfirmWhy::Upload));
}

/// Bandcamp's pages are the artists' and labels' own; one that only names the artist is somebody else's.
#[test]
fn a_shops_page_is_sure_for_whom_it_credits() {
    let w = Wanted {
        title: "Night Forest",
        artist: "Kai Moreno",
        album: None,
        duration_ms: Some(102_000),
        origin: SongOrigin::Release,
    };
    let pick = |title: &str, by: &str| {
        let by = [by.to_owned()];
        score(&w, &Offer { kind: OfferKind::Page, ..offer(title, &by, 102) }).pick(MatchProfile::Stream)
    };
    assert_eq!(pick("Night Forest", "Kai Moreno"), Pick::Take);
    assert_eq!(pick("Kai Moreno - Night Forest", "Moth"), Pick::Confirm(ConfirmWhy::Upload));
    assert_eq!(pick("Night Forest", "Kai Moreno Tribute Band"), Pick::Ask);
}

/// What an upload says it is keeps it from being a guess too, and so does a length that isn't told.
#[test]
fn an_upload_of_something_else_is_no_guess() {
    let w = Wanted {
        title: "Night Forest",
        artist: "Kite",
        album: None,
        duration_ms: Some(174_000),
        origin: SongOrigin::Release,
    };
    let by = vec!["Somebody".to_owned()];
    let may = |title: &str, secs: Option<u64>| {
        let mut o = offer(title, &by, secs.unwrap_or(0));
        o.kind = OfferKind::Upload;
        o.version = RecordingVersion::Unknown;
        o.duration_ms = secs.map(|s| s * 1000);
        may_be_guessed(&o, &score(&w, &o))
    };
    assert!(may("Kite - Night Forest", Some(175)));
    assert!(!may("Kite - Night Forest", Some(179)), "another length");
    assert!(!may("Kite - Night Forest", None), "no length");
    assert!(!may("Night Forest", Some(174)), "by nobody");
    assert!(!may("Kite Vs Moth Ray - Night Forest", Some(174)));
    assert!(!may("Kite - Night Forest cover by Moth", Some(174)));
}

#[test]
fn a_fan_upload_is_never_sure_on_a_weak_match() {
    let w = Wanted {
        title: "Night Forest",
        artist: "Kai Moreno",
        album: Some("Star Quest"),
        duration_ms: Some(102_000),
        origin: SongOrigin::Release,
    };
    let video = |t: &str, secs: Option<u64>| {
        let ch = vec!["someone".to_owned()];
        let mut o = offer(t, &ch, secs.unwrap_or(0));
        o.kind = OfferKind::Video;
        o.duration_ms = secs.map(|s| s * 1000);
        score(&w, &o)
    };
    // A title one letter off: close by edit distance, not the same title.
    assert!(!video("Kai Moreno - Night Forests", Some(102)).sure(MatchProfile::Own));
    // The length unknown, or 5 s off.
    assert!(!video("Kai Moreno - Night Forest", None).sure(MatchProfile::Own));
    assert!(!video("Kai Moreno - Night Forest", Some(110)).sure(MatchProfile::Stream));
    // The artist not named at all.
    assert!(!video("Night Forest", Some(102)).sure(MatchProfile::Own));
    // Another version.
    assert!(!video("Kai Moreno - Night Forest (Live)", Some(102)).sure(MatchProfile::Own));
    // A cover named after the artist ("in the style of").
    assert!(!video("Night Forest (Kai Moreno cover)", Some(102)).sure(MatchProfile::Own));
}

#[test]
fn an_official_video_by_the_credited_artist_is_not_a_fan_upload() {
    let w = Wanted {
        title: "Night Forest",
        artist: "Kai Moreno",
        album: None,
        duration_ms: Some(102_000),
        origin: SongOrigin::Release,
    };
    let ch = vec!["Kai Moreno".to_owned()];
    let mut o = offer("Night Forest", &ch, 102);
    o.kind = OfferKind::Video;
    let s = score(&w, &o);
    assert!(s.basis == ArtistBasis::Credited && s.exact && s.sure(MatchProfile::Own), "{s:?}");
}

/// A video of a video-origin song from a channel that names neither artist nor album.
fn video_origin_row(title: &str, secs: u64, origin: SongOrigin) -> StreamScore {
    let w = Wanted {
        title: "Night Forest",
        artist: "Kai Moreno",
        album: Some("Star Quest Melodies"),
        duration_ms: Some(102_000),
        origin,
    };
    let ch = vec!["someone".to_owned()];
    let mut o = offer(title, &ch, secs);
    o.kind = OfferKind::Video;
    score(&w, &o)
}

#[test]
fn a_video_origin_song_streams_from_any_uploader_and_owning_waits_for_the_user() {
    let s = video_origin_row("Night Forest", 103, SongOrigin::Video);
    assert_eq!(s.basis, ArtistBasis::VideoOrigin, "{s:?}");
    assert_eq!(s.pick(MatchProfile::Stream), Pick::Take);
    assert_eq!(s.pick(MatchProfile::Own), Pick::Confirm(ConfirmWhy::VideoOrigin));
    assert!(!s.sure(MatchProfile::Own));
    // Owning: never without the user's yes, and only for the stream they confirmed.
    assert_eq!(OwnPermit::grant(&s, "abc", None), None);
    assert_eq!(OwnPermit::grant(&s, "abc", Some(&UserConfirmation { stream: "xyz" })), None);
    let permit = OwnPermit::grant(&s, "abc", Some(&UserConfirmation { stream: "abc" }));
    assert_eq!(permit.as_ref().map(OwnPermit::basis), Some(OwnBasis::Confirmed));
    assert_eq!(permit.as_ref().map(OwnPermit::stream), Some(&"abc"));
    // The same row for a song released on an album: someone else's video, never taken.
    let s = video_origin_row("Night Forest", 103, SongOrigin::Release);
    assert_eq!((s.basis, s.pick(MatchProfile::Stream)), (ArtistBasis::Unmatched, Pick::Ask));
    // A weak match stays a question even for a video-origin song.
    assert_eq!(video_origin_row("Night Forests", 102, SongOrigin::Video).pick(MatchProfile::Stream), Pick::Ask);
    assert_eq!(video_origin_row("Night Forest", 115, SongOrigin::Video).pick(MatchProfile::Stream), Pick::Ask);
}

/// "Mano Negra Vs Missy Elliot - Mala Vida", a mashup, played as Mano Negra's song (owner, 2026-12-26).
#[test]
fn a_mix_of_two_artists_is_neither_ones_song() {
    let by = vec!["DJ Somebody".to_owned()];
    let w =
        |title, artist| Wanted { title, artist, album: None, duration_ms: Some(174_000), origin: SongOrigin::Release };
    let row = |title| Offer { kind: OfferKind::Video, ..offer(title, &by, 174) };
    let pick = |wanted: Wanted<'_>, title| score(&wanted, &row(title)).pick(MatchProfile::Stream);
    let yes = Pick::Confirm(ConfirmWhy::Upload);
    assert_eq!(pick(w("Night Forest", "Kite"), "Kite - Night Forest"), yes);
    assert_eq!(pick(w("Night Forest", "Kite"), "Kite Vs Moth Ray - Night Forest"), Pick::Ask);
    assert_eq!(pick(w("Night Forest", "Kite"), "Kite vs. Moth Ray - Night Forest"), Pick::Ask);
    assert_eq!(pick(w("Night Forest", "Kite vs. Moth Ray"), "Kite vs. Moth Ray - Night Forest"), yes);
}

#[test]
fn a_sure_song_is_owned_without_asking() {
    let a = vec!["Kite".to_owned()];
    let w = Wanted {
        title: "Night Forest",
        artist: "Kite",
        album: None,
        duration_ms: Some(200_000),
        origin: SongOrigin::Release,
    };
    let s = score(&w, &offer("Night Forest", &a, 200));
    assert_eq!(OwnPermit::grant(&s, 7, None).map(|p| p.basis()), Some(OwnBasis::Sure));
}

#[test]
fn soundtrack_wrappers_and_source_groups_are_decorations() {
    // The shapes of the eval's misses (names changed): "<work> OST: <disc-track> <title>",
    // "<work> OST - <disc-track> - <title>", a bare track number, and a wanted title that
    // names its game in a trailing group.
    let none: Vec<String> = Vec::new();
    assert!(same_title(
        "Chase ~ Keep Running (Courtroom Tales - Twin Fates)",
        "Twin Fates OST: 1-11 Chase ~ Keep Running",
        &none
    ));
    assert!(same_title(
        "Hero ~ Objection! 2012 (Puzzle Doctor vs. Courtroom Tales)",
        "PDvsCT OST - 2-18 - Hero ~ Objection! 2012",
        &none
    ));
    assert!(same_title("The Tin Robot", "30 The Tin Robot", &none));
    assert!(same_title("Night Forest", "Star Quest Soundtrack - 07. Night Forest", &none));
    // Numbers that are the title stay: one word after a bare number, a year, other numbers.
    assert!(!same_title("Balloons", "99 Balloons", &none));
    assert!(!same_title("Hero ~ Objection! 2012", "Hero ~ Objection! 2013", &none));
    assert!(!same_title("Long Song (Part 1)", "Long Song (Part 2)", &none));
    assert_eq!(without_track_number("1979"), None);
    assert_eq!(without_track_number("22"), None);
    // A head without a soundtrack word is not a wrapper.
    assert_eq!(soundtrack_head("Live: The Night Forest"), None);
}

#[test]
fn the_length_tolerance_grows_with_the_length_and_streaming_is_looser() {
    assert_eq!(MatchProfile::Own.length_tolerance_ms(200_000), 3_000);
    assert_eq!(MatchProfile::Own.length_tolerance_ms(1_260_000), 12_600, "1 % of a 21-minute side");
    assert_eq!(MatchProfile::Stream.length_tolerance_ms(200_000), 6_000);
    assert_eq!(MatchProfile::Stream.length_tolerance_ms(1_260_000), 31_500);
    // A 21-minute side 11 s off (a remaster) is the same recording for both.
    let a = vec!["Kite".to_owned()];
    let w = Wanted {
        title: "Long Song (Part 2)",
        artist: "Kite",
        album: None,
        duration_ms: Some(1_260_000),
        origin: SongOrigin::Release,
    };
    let s = score(&w, &offer("Long Song (Pt. II) [2001 Remaster]", &a, 1271));
    assert!(s.sure(MatchProfile::Own) && s.sure(MatchProfile::Stream), "{s:?}");
    // A 3-minute song 5 s off: fine to play, not to download.
    let w = Wanted {
        title: "Night Forest",
        artist: "Kite",
        album: None,
        duration_ms: Some(200_000),
        origin: SongOrigin::Release,
    };
    let s = score(&w, &offer("Night Forest", &a, 205));
    assert!(s.sure(MatchProfile::Stream) && !s.sure(MatchProfile::Own), "{s:?}");
}

#[test]
fn a_different_album_never_vetoes_a_sure_match() {
    let a = vec!["Kite".to_owned()];
    let w = Wanted {
        title: "Night Forest",
        artist: "Kite",
        album: Some("Paper"),
        duration_ms: Some(200_000),
        origin: SongOrigin::Release,
    };
    let mut o = offer("Night Forest", &a, 200);
    o.album = Some("Greatest Hits of the Century");
    let s = score(&w, &o);
    assert!(s.album.is_some_and(|x| x < 0.5));
    assert!(s.sure(MatchProfile::Own) && s.sure(MatchProfile::Stream), "{s:?}");
}

#[test]
fn aliases_from_any_source_combine_into_one_lookup() {
    let mut book = Aliases::default();
    book.add("\u{661f}\u{91ce}\u{5149}", "Hikari Hoshino", AliasRelation::Same, AliasSource::MusicBrainz);
    book.add("Hikari Hoshino", "\u{661f}\u{91ce}\u{5149}", AliasRelation::Same, AliasSource::Catalogue);
    book.add("Ana Ruiz", "Los Faroles", AliasRelation::BandMember, AliasSource::MusicBrainz);
    let w = Wanted {
        title: "Night Forest",
        artist: "Hikari Hoshino",
        album: None,
        duration_ms: Some(200_000),
        origin: SongOrigin::Release,
    };
    let jp = vec!["\u{661f}\u{91ce}\u{5149}".to_owned()];
    assert!(!score(&w, &offer("Night Forest", &jp, 200)).sure(MatchProfile::Own), "unknown without the book");
    let s = score_with(&w, &offer("Night Forest", &jp, 200), &book);
    assert!((s.artist - 1.0).abs() < 1e-9 && s.sure(MatchProfile::Own), "{s:?}");
    assert_eq!(
        book.sources("Hikari Hoshino", "\u{661f}\u{91ce}\u{5149}"),
        [AliasSource::MusicBrainz, AliasSource::Catalogue]
    );
    // A member credited as the band: strong, not identical.
    let band = vec!["Los Faroles".to_owned()];
    assert!(same_artist_with("Ana Ruiz", &band, &book));
    let w = Wanted {
        title: "Night Forest",
        artist: "Ana Ruiz",
        album: None,
        duration_ms: Some(200_000),
        origin: SongOrigin::Release,
    };
    let s = score_with(&w, &offer("Night Forest", &band, 200), &book);
    assert!((s.artist - CONTAINED_ARTIST).abs() < 1e-9, "{s:?}");
}

#[test]
fn a_reading_helps_the_names_and_never_the_version_or_length() {
    const TITLE: &str = "Merry Christmas Mr. Lawrence";
    let name = vec!["Ryuichi Sakamoto".to_owned()];
    let w = Wanted {
        title: "戦場のメリークリスマス",
        artist: "坂本龍一",
        album: None,
        duration_ms: Some(284_000),
        origin: SongOrigin::Release,
    };
    let reading = |title: &str, secs: u64| Reading {
        title: title.into(),
        artist: name[0].clone(),
        album: None,
        duration_ms: Some(secs * 1000),
    };
    let live = format!("{TITLE} (Live)");
    let offers = [offer(&live, &name, 284), offer(TITLE, &name, 284)];
    let sure = |readings: &[Reading]| {
        let ranked = rank_with(&w, readings, &offers, &Aliases::default());
        ranked[0].1.sure(MatchProfile::Own).then_some(ranked[0].0)
    };
    assert_eq!(sure(&[]), None, "our tags alone don't find it");
    assert_eq!(sure(&[reading(TITLE, 283)]), Some(1), "the studio row, not the live one");
    assert_eq!(sure(&[reading(&live, 284)]), None, "another version under the same ISRC");
    assert_eq!(sure(&[reading(TITLE, 200)]), None, "another edit under the same ISRC");
}

/// "Cry for Judas" (owner, 2026-12-24): the services' rows of a session's take, one of them the whole session.
#[test]
fn the_same_recording_is_told_from_the_albums_and_a_whole_concert_is_left_out() {
    let goats = vec!["The Mountain Goats".to_owned()];
    let w = Wanted {
        title: "Cry for Judas - Jordan Lake Sessions Volume 1",
        artist: "The Mountain Goats",
        album: Some("The Jordan Lake Sessions: Volumes 1 and 2"),
        duration_ms: Some(214_000),
        origin: SongOrigin::Release,
    };
    let offers = [
        offer("Cry for Judas", &goats, 193),
        offer("Cry for Judas (Jordan Lake Sessions Volume 1)", &goats, 215),
        Offer { duration_ms: None, ..offer("Cry for Judas (Jordan Lake Sessions Volume 1)", &goats, 0) },
        offer("Cry for Judas (Jordan Lake Sessions Volume 1)", &goats, 4_823),
        offer("Cry for Judas (Cover)", &goats, 214),
    ];
    let kin: Vec<_> = rank_versions(&w, &offers);
    assert_eq!(kin, vec![(1, Kin::Same), (2, Kin::Same), (0, Kin::Version), (4, Kin::Cover)]);
}

/// The owner's case (2026-12-14): the live take from "Radical Action …" (6:57) is wanted; the
/// providers list the 1969 studio takes (7:14, 10:03), a live video, and a tribute band's cover.
#[test]
fn a_live_albums_song_lists_its_live_takes_first_and_covers_last() {
    use Kin::{Cover, Same, Version};
    let kc = vec!["King Crimson".to_owned()];
    let tribute = vec!["King Crimson Tribute Band".to_owned()];
    let w = Wanted {
        title: "The Court of the Crimson King",
        artist: "King Crimson",
        album: Some("Radical Action to Unseat the Hold of Monkey Mind (Live)"),
        duration_ms: Some(417_000),
        origin: SongOrigin::Release,
    };
    let title = "The Court of the Crimson King";
    let on = |secs, album| Offer { album: Some(album), ..offer(title, &kc, secs) };
    let offers = [
        on(434, "In the Court of the Crimson King"),
        on(603, "In the Court of the Crimson King (Expanded Edition)"),
        on(417, "Radical Action to Unseat the Hold of Monkey Mind (Live)"),
        Offer {
            kind: OfferKind::Video,
            version: RecordingVersion::Unknown,
            ..offer("The Court of the Crimson King (Live in Mexico City)", &kc, 430)
        },
        offer("The Court of the Crimson King (Cover)", &tribute, 418),
    ];
    // The live album's row is live though its title doesn't say so.
    assert_eq!(score(&w, &offers[2]).version, VersionAgreement::Same);
    assert_eq!(score(&w, &offers[0]).version, VersionAgreement::Conflicting);
    let order = rank_versions(&w, &offers);
    assert_eq!(
        order,
        vec![(2, Same), (3, Version), (0, Version), (1, Version), (4, Cover)],
        "live takes, closest first; studio takes; the cover last"
    );
    // The matcher's own choice is the live take too.
    assert_eq!(rank(&w, &offers)[0].0, 2);
}

#[test]
fn a_song_quoted_beside_its_artist_is_that_song() {
    let artists = ["Moth Choir".to_owned()];
    for t in ["Moth Choir「目覚め」Official Music Video", "Moth Choir 「目覚め」【MV】", "「目覚め」Moth Choir"]
    {
        assert!(same_title("目覚め", t, &artists), "{t}");
    }
    for t in [
        "Moth Choir「目覚め」Live at Tide Hall",
        "Moth Choir「目覚め」covered by Paper Lung",
        "Moth Choir「夜明け」Official Music Video",
        "Paper Lung「目覚め」",
    ] {
        assert!(!same_title("目覚め", t, &artists), "{t}");
    }
}
