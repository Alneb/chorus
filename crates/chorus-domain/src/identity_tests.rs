use super::*;

fn rec(title: &str, ms: Option<u64>) -> RecordingFacts {
    RecordingFacts {
        mbids: vec![],
        linked: Vec::new(),
        isrcs: vec![],
        artists: vec![1],
        lead: Some(1),
        guests: Guests::of(&[], Title::parse(title).guests()),
        title: Title::parse(title),
        less_album: None,
        duration_ms: ms,
        releases: vec![],
        heard_on: HeardOn::Unknown,
        albums: vec![],
        remastered: crate::title::mentions_remaster(title),
    }
}

fn on(title: &str, ms: Option<u64>, album: &str) -> RecordingFacts {
    RecordingFacts { albums: vec![crate::title::album_key(album)], ..rec(title, ms) }
}

/// The owner's questions of 2026-12-16: an upload a few seconds off, and Bandcamp's rows, which
/// have no length.
#[test]
fn albums_that_agree_decide_what_a_length_leaves_open() {
    let owned = on("Echoes", Some(438_000), "Breathless");
    let edition = on("Echoes (Remastered 2023)", Some(441_500), "Breathless (2023 Remastered & Expanded Edition)");
    assert!(matches!(verdict(&owned, &edition), Verdict::Merge { .. }), "one album, two editions");
    let upload = on("Echoes", Some(441_500), "Echoes");
    assert!(matches!(verdict(&owned, &upload), Verdict::Merge { .. }), "an upload filed as a single");
    let sessions = on("Echoes", Some(441_500), "The Barn Sessions");
    assert!(matches!(verdict(&owned, &sessions), Verdict::Review { .. }), "another album: another take?");
    let coded = |r: &RecordingFacts, i: &str| RecordingFacts { isrcs: vec![i.into()], ..r.clone() };
    let (a, b) = (coded(&owned, "A"), coded(&on("Echoes", Some(441_500), "Breathless"), "B"));
    assert!(matches!(verdict(&a, &b), Verdict::Review { .. }), "different ISRCs: another mix?");

    assert!(matches!(verdict(&owned, &on("Echoes", None, "Breathless")), Verdict::Merge { .. }));
    assert_eq!(verdict(&owned, &on("Echoes", None, "Live at the Barn")), Verdict::Distinct);
    assert_eq!(verdict(&owned, &on("Echoes", None, "Breathless (Live)")), Verdict::Distinct);
    assert_eq!(verdict(&owned, &on("Echoes", None, "Echoes")), Verdict::Distinct);
}

/// By artist 1 and these guests, in the credit.
fn with(r: RecordingFacts, guests: &[(i64, &str)]) -> RecordingFacts {
    let names: Vec<String> = guests.iter().map(|(_, n)| (*n).to_owned()).collect();
    let artists = [1].into_iter().chain(guests.iter().map(|(id, _)| *id)).collect();
    RecordingFacts { artists, guests: Guests::of(&names, r.title.guests()), ..r }
}

/// Owner, 2026-12-23: a file credits the guest, the stream of it writes them in the title.
#[test]
fn a_guest_named_in_one_title_only_is_the_same_song() {
    let file = with(on("Paper Moon", Some(240_160), "Lanterns"), &[(2, "Ana Ríos")]);
    for title in ["Paper Moon (feat. Ana Ríos)", "Paper Moon (feat. Ana Rios de Los Faroles)", "Paper Moon"] {
        let stream = on(title, Some(241_000), "Lanterns");
        assert!(matches!(verdict(&file, &stream), Verdict::Merge { .. }), "{title}");
    }
    let told = on("Paper Moon (feat. Ana Ríos)", Some(241_000), "Another Album");
    assert!(matches!(verdict(&file, &told), Verdict::Merge { .. }), "the title names her, on whichever album");
}

#[test]
fn a_guest_joins_nothing_that_is_another_take_or_another_guests() {
    let file = with(on("Paper Moon", Some(240_000), "Lanterns"), &[(2, "Ana Ríos")]);
    let of = |title: &str, ms| on(title, Some(ms), "Lanterns");
    assert_eq!(verdict(&file, &of("Paper Moon (feat. Leo)", 240_000)), Verdict::Distinct, "another guest");
    assert_eq!(
        verdict(&of("Paper Moon (feat. Ana Ríos)", 240_000), &of("Paper Moon (feat. Leo)", 240_000)),
        Verdict::Distinct
    );
    assert_eq!(verdict(&file, &of("Paper Moon (feat. Ana Ríos)", 242_500)), Verdict::Distinct, "2.5 s apart");
    let unknown = on("Paper Moon (feat. Ana Ríos)", None, "Lanterns");
    assert_eq!(verdict(&file, &unknown), Verdict::Distinct, "a length unknown");
    for other in ["Paper Moon (feat. Ana Ríos) [Live]", "Paper Moon (feat. Ana Ríos) (Night Remix)"] {
        assert_eq!(verdict(&file, &of(other, 240_000)), Verdict::Distinct, "{other}");
    }
    let live = |r: RecordingFacts| RecordingFacts { heard_on: HeardOn::Live, ..r };
    assert_eq!(verdict(&live(file.clone()), &live(of("Paper Moon (feat. Ana Ríos)", 240_000))), Verdict::Distinct);
    let led = RecordingFacts { lead: Some(2), ..of("Paper Moon (feat. Ana Ríos)", 240_000) };
    assert_eq!(verdict(&file, &led), Verdict::Distinct, "another first artist");
    let known = |r: &RecordingFacts, m: &str| RecordingFacts { mbids: vec![m.into()], ..r.clone() };
    let stream = of("Paper Moon (feat. Ana Ríos)", 240_000);
    assert_eq!(verdict(&known(&file, "a"), &known(&stream, "b")), Verdict::Distinct, "MusicBrainz has two");
}

/// "(with B)" behind the name is B's credit; a title that only says "with" is not.
#[test]
fn with_a_guest_behind_the_title_is_the_credited_song() {
    let title = "Paper Moon (with Ana Ríos)";
    let named = with(on(title, Some(240_000), "Harbour"), &[(2, "Ana Ríos")]);
    assert_eq!(less_guest(&named), Some(Title::parse("Paper Moon").core_key()));
    let plain = on("Paper Moon", Some(240_500), "Lanterns");
    assert!(matches!(verdict(&named, &with(plain.clone(), &[(2, "Ana Ríos")])), Verdict::Merge { .. }));
    assert!(matches!(verdict(&named, &plain), Verdict::Merge { .. }), "the title tells whom the other leaves out");
    assert_eq!(verdict(&named, &with(plain.clone(), &[(3, "Leo")])), Verdict::Distinct, "another guest");
    assert_eq!(verdict(&named, &on("Paper Moon", Some(250_000), "Lanterns")), Verdict::Distinct, "another length");
    let uncredited = on(title, Some(240_000), "Harbour");
    assert_eq!(verdict(&uncredited, &plain), Verdict::Distinct, "nobody says this is a person");
    assert_eq!(less_guest(&with(rec("Dance (With You)", None), &[(2, "Ana Ríos")])), None);
}

#[test]
fn a_title_in_one_word_or_in_two_is_one_song() {
    let one = on("Bigfoot", Some(200_000), "Tracks");
    assert!(matches!(verdict(&one, &on("Big Foot", Some(201_000), "Harbour")), Verdict::Merge { .. }));
    assert_eq!(verdict(&one, &on("Big Foot", Some(204_000), "Harbour")), Verdict::Distinct, "another length");
    assert_eq!(verdict(&one, &on("Big Foot (Live)", Some(200_000), "Harbour")), Verdict::Distinct, "another take");
    assert_eq!(verdict(&one, &rec("Big Foot", None)), Verdict::Distinct, "nobody knows how long");
}

/// What an album's track list or a code told of one, the other's tag says.
#[test]
fn a_tag_and_a_found_record_are_one_musicbrainz_recording() {
    let tagged = RecordingFacts { mbids: vec!["m1".into()], ..rec("Ame", Some(200_000)) };
    let found = |m: &str| RecordingFacts { linked: vec![m.into()], ..rec("Rain", Some(200_000)) };
    assert!(matches!(verdict(&tagged, &found("m1")), Verdict::Merge { .. }));
    assert_eq!(verdict(&tagged, &found("m2")), Verdict::Distinct);
}

/// A singer's old recording under a new orchestra runs as long: only a person can tell.
#[test]
fn more_people_on_another_album_are_a_question() {
    let orchestra = with(on("Paper Moon", Some(240_000), "Symphonic"), &[(2, "City Orchestra")]);
    let song = on("Paper Moon", Some(241_500), "Lanterns");
    assert!(matches!(verdict(&orchestra, &song), Verdict::Review { .. }));
    let single = on("Paper Moon", Some(241_500), "Paper Moon");
    assert!(matches!(verdict(&orchestra, &single), Verdict::Merge { .. }), "an upload names one artist");
}

/// YouTube Music writes a Japanese title in both scripts, a file in one.
#[test]
fn a_title_in_two_scripts_is_the_song_in_either() {
    let both = rec("雨の夜 - Ame no Yoru", Some(256_000));
    for one in ["雨の夜", "Ame no Yoru"] {
        assert!(matches!(verdict(&both, &rec(one, Some(255_500))), Verdict::Merge { .. }), "{one}");
        assert_eq!(verdict(&both, &rec(one, Some(252_000))), Verdict::Distinct, "{one}: another cut");
        assert_eq!(verdict(&both, &rec(one, None)), Verdict::Distinct, "{one}: a length unknown");
    }
    assert_eq!(verdict(&both, &rec("雨の夜 (Live)", Some(256_000))), Verdict::Distinct);
    for (a, b) in [
        ("Paper Moon", "Paper Moon (Leo & Ana Reinterpretation)"),
        ("Paper Moon", "Paper Moon (1981 Re-recording)"),
        ("Paper Moon", "Paper Moon - With sing"),
        ("Paper Moon", "Paper Moon (Live) (Official Video)"),
    ] {
        assert_eq!(verdict(&rec(a, Some(200_000)), &rec(b, Some(200_000))), Verdict::Distinct, "{b}");
    }
}

#[test]
fn what_an_upload_adds_to_a_title_makes_no_second_song() {
    for upload in ["Paper Moon (Official Visual Video)", "Paper Moon [Official Audio]", "Topic - Paper Moon"] {
        let (song, upload) = (rec("Paper Moon", Some(200_000)), rec(upload, Some(201_000)));
        assert!(matches!(verdict(&song, &upload), Verdict::Merge { .. }));
        assert_eq!(verdict(&rec("Paper Moon", Some(215_000)), &upload), Verdict::Distinct, "a video with an intro");
    }
}

/// An album's instrumentals run exactly as long as its songs, under the same titles.
#[test]
fn an_album_of_other_takes_is_not_the_album() {
    let song = on("Archangel", Some(238_000), "Untrue");
    for other in ["Untrue (Instrumentals)", "Untrue (Instrumental)", "Untrue (Acoustic)", "Untrue (Remix)"] {
        assert_eq!(verdict(&song, &on("Archangel", Some(238_000), other)), Verdict::Distinct, "{other}");
    }
    // An edition of the album, and an album that only sounds like one, are judged as ever.
    for same in ["Untrue (2017 Remix / Expanded Edition)", "Untrue (Deluxe)", "Rival Dealer"] {
        assert!(matches!(verdict(&song, &on("Archangel", Some(238_000), same)), Verdict::Merge { .. }), "{same}");
    }
}

fn verdict(a: &RecordingFacts, b: &RecordingFacts) -> Verdict {
    let one = judge_recordings(a, b).0;
    assert_eq!(one, judge_recordings(b, a).0, "symmetric");
    one
}

#[test]
fn identifiers_decide_first() {
    let (mut a, mut b) = (rec("A", Some(100_000)), rec("Totally different", Some(112_000)));
    a.isrcs = vec!["GBAYE1800888".into()];
    b.isrcs = vec!["GBAYE1800888".into(), "X".into()];
    assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }), "a shared ISRC");
    a.mbids = vec!["m1".into()];
    b.mbids = vec!["m2".into()];
    assert_eq!(verdict(&a, &b), Verdict::Distinct, "MusicBrainz split them");
    b.mbids.push("m1".into());
    assert_eq!(judge_recordings(&a, &b).1, vec![Evidence::Mbid { value: "m1".into() }]);
}

/// Labels gave one code to an edit and the full song, and to two songs of one concert [G-072].
#[test]
fn a_shared_isrc_proves_nothing_when_the_lengths_are_far_apart() {
    let coded = |title: &str, ms| RecordingFacts { isrcs: vec!["USMO16700534".into()], ..on(title, ms, "Hits") };
    let edit = coded("I Heard It Through the Grapevine", Some(195_000));
    let full = coded("I Heard It Through the Grapevine", Some(301_000));
    assert_eq!(verdict(&edit, &full), Verdict::Distinct, "an edit beside the full song");
    let (one, other) = (coded("Lust for Life", Some(314_000)), coded("The Passenger", Some(341_000)));
    assert_eq!(verdict(&one, &other), Verdict::Distinct, "two songs");
    let cut = coded("I Heard It Through the Grapevine", Some(287_000));
    assert!(matches!(verdict(&full, &cut), Verdict::Merge { .. }), "14 s: a longer fade");
    let unknown = coded("I Heard It Through the Grapevine", None);
    assert!(matches!(verdict(&edit, &unknown), Verdict::Merge { .. }), "no length says otherwise");
    let same = |r: &RecordingFacts| RecordingFacts { mbids: vec!["m".into()], ..r.clone() };
    assert!(matches!(verdict(&same(&edit), &same(&full)), Verdict::Merge { .. }), "MusicBrainz says so");
}

/// The strict rule, on a real pair by Kate Bush.
#[test]
fn a_remaster_within_two_seconds_merges() {
    let (a, b) = (rec("Cloudbusting", Some(309_000)), rec("Cloudbusting - 2018 Remaster", Some(310_000)));
    assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }));
    let far = rec("Cloudbusting - 2018 Remaster", Some(313_000));
    assert!(matches!(verdict(&a, &far), Verdict::Review { .. }), "4 s apart: ask");
    let other = rec("Cloudbusting - 2018 Remaster", Some(330_000));
    assert_eq!(verdict(&a, &other), Verdict::Distinct);
    assert!(matches!(verdict(&a, &rec("Cloudbusting", None)), Verdict::Review { .. }), "no length: ask");
}

/// Owner (session 006): different ISRCs merge on name + length only with a remaster word.
#[test]
fn different_isrcs_need_a_remaster_word() {
    let mut a = rec("Moonchild (including The Dream and The Illusion)", Some(733_080));
    let mut b = rec("Moonchild - Including \"The Dream\" and \"The Illusion\"", Some(732_807));
    a.isrcs = vec!["GBCTX9900194".into()];
    b.isrcs = vec!["GBCTX1400803".into()];
    assert!(matches!(verdict(&a, &b), Verdict::Review { .. }), "a new mix could look like this");
    b.remastered = true; // its album: "(Expanded & Remastered Original Album Mix)"
    assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }));
    b.isrcs.clear();
    b.remastered = false;
    assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }), "one side without an ISRC: the length rule");
}

/// The catalogue's text fallback: a merge beats a review, then the earlier candidate wins.
#[test]
fn best_match_prefers_a_merge_then_the_closest_length() {
    let mut song = rec("Echoes", Some(441_000));
    song.isrcs = vec!["FR6V80444766".into()];
    let with = |title: &str, ms: u64, isrc: &str, remastered: bool| {
        let mut c = rec(title, Some(ms));
        c.isrcs = vec![isrc.into()];
        c.remastered = remastered;
        c
    };
    let reissue = with("Echoes", 441_000, "GBF077820290", false);
    let remaster = with("Echoes - Remastered 2023", 442_500, "GBUM72301060", true);
    let other = with("Song Within A Song", 441_000, "GBF077621300", false);
    let (i, v, _) = best_match(&song, &[other.clone(), reissue.clone(), remaster.clone()]).unwrap();
    assert_eq!(i, 2, "the remaster merges, so it beats the closer plain reissue (a review)");
    assert!(matches!(v, Verdict::Merge { .. }));
    let (i, v, _) = best_match(&song, &[with("Echoes", 444_000, "X", false), reissue]).unwrap();
    assert_eq!(i, 0, "two reviews: the earlier (more popular) one");
    assert!(matches!(v, Verdict::Review { .. }));
    assert!(best_match(&song, &[other]).is_none());
    // Name keys work as the artist identity too (the catalogue's artists are not chorus ids).
    let keyed = |title: &str, artist: &str| RecordingFacts {
        linked: Vec::new(),
        mbids: vec![],
        isrcs: vec![],
        artists: vec![crate::key::NameKey::artist(artist)],
        lead: None,
        guests: Guests::default(),
        title: Title::parse(title),
        less_album: None,
        duration_ms: Some(200_000),
        releases: vec![],
        heard_on: HeardOn::Unknown,
        albums: vec![],
        remastered: false,
    };
    let one = keyed("Cloudbusting", "Kate Bush");
    assert!(best_match(&one, &[keyed("Cloudbusting", "KATE BUSH")]).is_some());
    assert!(best_match(&one, &[keyed("Cloudbusting", "Kate Bushes")]).is_none());
}

#[test]
fn versions_artists_and_shared_releases_keep_recordings_apart() {
    let a = rec("Red", Some(388_000));
    assert_eq!(verdict(&a, &rec("Red - Live", Some(388_500))), Verdict::Distinct);
    let mut other_artist = rec("Red", Some(388_000));
    (other_artist.artists, other_artist.lead) = (vec![2], Some(2));
    assert_eq!(verdict(&a, &other_artist), Verdict::Distinct);
    let (mut x, mut y) = (rec("Untitled", Some(60_000)), rec("Untitled", Some(60_500)));
    x.releases = vec![Placement::at(7, Some((1, 1)))];
    y.releases = vec![Placement::at(7, Some((1, 2)))];
    assert_eq!(verdict(&x, &y), Verdict::Distinct, "two tracks of one album");
}

/// Owner, 2026-12-15, *Still Fools*: an OPUS with no track number (5:33) beside the FLAC track 1
/// (5:32) was a second row of the album.
#[test]
fn an_unnumbered_copy_is_the_albums_song() {
    let on = |title: &str, ms: u64, at: Option<(i64, i64)>| {
        let mut r = rec(title, Some(ms));
        r.releases = vec![Placement::at(7, at)];
        r
    };
    let flac = on("Lord Of Light", 332_000, Some((1, 1)));
    let (v, why) = judge_recordings(&on("Lord of Light", 333_000, None), &flac);
    assert!(matches!(v, Verdict::Merge { .. }), "{v:?}");
    assert!(why.contains(&Evidence::SameAlbum));
    assert!(matches!(verdict(&on("Lord of Light", 336_500, None), &flac), Verdict::Merge { .. }), "a silent tail");
    assert_eq!(verdict(&on("Lord of Light", 360_000, None), &flac), Verdict::Distinct, "another take");
    assert_eq!(verdict(&on("Lord of Light (Live)", 332_000, None), &flac), Verdict::Distinct);
    assert_eq!(verdict(&on("Lord of Light", 332_000, None), &on("Lord of Light", 332_000, None)), Verdict::Distinct);
}

/// A download made before the album was out numbers its singles 1 and 2.
#[test]
fn a_copy_at_another_songs_place_is_the_albums_song() {
    let on = |title: &str, ms: u64, number: i64, misplaced: bool| {
        let at = Placement { misplaced, ..Placement::at(7, Some((1, number))) };
        RecordingFacts { releases: vec![at], ..rec(title, Some(ms)) }
    };
    let own = on("Marea", 308_354, 2, false);
    assert!(matches!(verdict(&on("Marea", 308_400, 1, true), &own), Verdict::Merge { .. }));
    assert_eq!(verdict(&on("Marea", 308_400, 1, false), &own), Verdict::Distinct, "two songs of one name");
    assert_eq!(verdict(&on("Marea", 311_000, 1, true), &own), Verdict::Distinct, "another cut");
}

/// A shop writes the session's name behind every song, and counts the second disc on from the first.
#[test]
fn a_title_with_its_albums_name_behind_it_is_the_albums_song() {
    const ALBUM: &str = "The Tide Hall Sessions: Volumes 1 and 2";
    let on = |title: &str, ms: u64, disc: i64, number: i64| {
        let mut r = rec(title, Some(ms));
        r.less_album = crate::title::without_album(&r.title, ALBUM);
        r.releases = vec![Placement::at(4, Some((disc, number)))];
        r.heard_on = HeardOn::Live;
        r
    };
    let own = on("Harbour", 214_563, 2, 7);
    let sold = on("Harbour - Tide Hall Sessions Volume 2", 214_564, 2, 24);
    assert!(matches!(verdict(&own, &sold), Verdict::Merge { .. }));
    let streamed = RecordingFacts {
        releases: vec![Placement::at(4, None)],
        ..on("Harbour (Tide Hall Sessions Volume 2)", 215_000, 1, 1)
    };
    assert!(matches!(verdict(&own, &streamed), Verdict::Merge { .. }));
    // Played twice, on another album, or called otherwise: two.
    assert_eq!(verdict(&own, &on("Harbour - Tide Hall Sessions Volume 1", 231_000, 1, 3)), Verdict::Distinct);
    let studio = RecordingFacts { releases: vec![Placement::at(9, Some((1, 3)))], ..on("Harbour", 214_000, 1, 3) };
    assert_eq!(verdict(&studio, &sold), Verdict::Distinct);
    assert_eq!(verdict(&own, &on("Harbour - Winter Hall Sessions", 214_564, 2, 8)), Verdict::Distinct);
    assert_eq!(verdict(&own, &on("Harbour", 214_564, 2, 8)), Verdict::Distinct, "two tracks of one name");
}

/// Owner, 2026-12-16, *Thick as a Brick*: the CD's two parts and the download of its remaster,
/// each at the same place, with other ISRCs and up to 10 s longer, were four rows.
#[test]
fn two_copies_at_one_place_of_an_album_are_one_song() {
    let on = |title: &str, ms: u64, number: i64, isrc: &str| {
        let mut r = rec(title, Some(ms));
        r.releases = vec![Placement::at(1, Some((1, number)))];
        r.isrcs = vec![isrc.parse().unwrap()];
        r
    };
    let cd = on("Thick as a Brick (Part 2)", 1_260_000, 2, "GBAYK1200122");
    let remaster = on("Thick as a Brick (Pt. II) - 1997 Remaster", 1_270_040, 2, "GBAYK9700044");
    assert!(matches!(verdict(&cd, &remaster), Verdict::Merge { .. }));
    let first = on("Thick as a Brick (Pt. I) - 1997 Remaster", 1_260_000, 1, "GBAYK9700043");
    assert_eq!(verdict(&cd, &first), Verdict::Distinct);
    let edit = on("Thick as a Brick (Part 2)", 169_000, 2, "GBAYK9700045");
    assert_eq!(verdict(&cd, &edit), Verdict::Distinct, "an excerpt");
}

fn only_on(title: &str, ms: u64, albums: &[AlbumSays]) -> RecordingFacts {
    RecordingFacts { heard_on: HeardOn::of(albums), ..rec(title, Some(ms)) }
}

fn album(title: &str) -> AlbumSays {
    AlbumSays { title: title.into(), ..AlbumSays::default() }
}

/// Tidy up's real questions (owner, 2026-12-15): the trivial one is decided, the open one is asked.
#[test]
fn a_compilation_reissues_the_song() {
    let british = AlbumSays { others: true, ..album("British 60s Pop") };
    let one = only_on("The House of the Rising Sun", 269_000, &[british]);
    let hits = album("Rock 'n' Roll - The Greatest Years - 1963-64, Vol. 1");
    let mut other = only_on("The House of the Rising Sun", 272_100, &[hits]);
    let (v, why) = judge_recordings(&one, &other);
    assert!(matches!(v, Verdict::Merge { .. }), "{v:?}");
    assert!(why.contains(&Evidence::Compilation), "it says why");
    // Two ISRCs 3 s apart may be a new recording for the compilation: still a question.
    let mut coded = one.clone();
    coded.isrcs = vec!["GBAYE6400001".into()];
    other.isrcs = vec!["USA370500001".into()];
    assert!(matches!(verdict(&coded, &other), Verdict::Review { .. }));
    other.duration_ms = Some(270_000);
    assert!(matches!(verdict(&coded, &other), Verdict::Merge { .. }), "of one length, an ISRC is only a reissue's");
    // Neither album is a compilation: "Nights" 5:00 and "Brasilian Skies" 4:55 is a real question.
    let nights = only_on("Nights", 300_000, &[album("Nights")]);
    assert!(matches!(
        verdict(&nights, &only_on("Nights", 295_000, &[album("Brasilian Skies")])),
        Verdict::Review { .. }
    ));
}

#[test]
fn a_live_albums_song_is_not_asked_about_beside_the_studio_one() {
    let live =
        AlbumSays { types: vec![SecondaryType::Live], ..album("Radical Action to Unseat the Hold of Monkey Mind") };
    let concert = only_on("Red", 388_000, &[live]);
    assert_eq!(verdict(&concert, &only_on("Red", 384_500, &[album("Red")])), Verdict::Distinct);
    let hits = only_on("Red", 384_500, &[album("The Essential King Crimson")]);
    assert_eq!(verdict(&concert, &hits), Verdict::Distinct, "nor merged with a compilation's studio take");
}

/// A concert as long as the other take, to the second: nothing but a person merges them, however
/// the ISRCs, a remaster word or a compilation would explain the rest.
#[test]
fn a_live_albums_song_of_the_same_length_is_asked_about() {
    let coded = |r: RecordingFacts, isrc: &str| RecordingFacts { isrcs: vec![isrc.into()], ..r };
    let concert = only_on("Red", 388_000, &[album("Live in Toronto")]);
    let others = [album("Greatest Hits"), album("Red"), album("Red (Remastered)"), AlbumSays::default()];
    for other in others {
        let remastered = crate::title::mentions_remaster(&other.title);
        let studio = RecordingFacts { remastered, ..only_on("Red", 389_000, std::slice::from_ref(&other)) };
        let (v, why) = judge_recordings(&concert, &studio);
        assert!(matches!(v, Verdict::Review { .. }), "{other:?}: {v:?}");
        assert!(why.contains(&Evidence::LiveAlbum), "it says why");
        let v = verdict(&coded(concert.clone(), "GBAAA7400001"), &coded(studio, "GBAAA9600001"));
        assert!(matches!(v, Verdict::Review { .. }), "ISRCs differ, {other:?}: {v:?}");
    }
    let again = only_on("Red", 389_000, &[album("Live at Orpheum")]);
    assert!(matches!(verdict(&concert, &again), Verdict::Merge { .. }), "both are live: the usual rules");
    let shared = [coded(concert, "GBAAA7400001"), coded(only_on("Red", 389_000, &[album("Red")]), "GBAAA7400001")];
    assert!(matches!(verdict(&shared[0], &shared[1]), Verdict::Merge { .. }), "one ISRC is one recording");
}

/// A stream whose service named no album may be the concert: it isn't ruled out.
#[test]
fn a_live_albums_plain_title_is_the_take_that_says_live() {
    let monkey = "Radical Action (To Unseat the Hold of Monkey Mind)";
    let cd = AlbumSays { types: vec![SecondaryType::Live], ..album(monkey) };
    let live = |title: &str, ms, a: &AlbumSays, isrc: &str| RecordingFacts {
        isrcs: vec![isrc.to_owned()],
        albums: vec![crate::title::album_key(&a.title)],
        ..only_on(title, ms, std::slice::from_ref(a))
    };
    let other = album("Radical Action (To Unseat the Hold of Monkey Mind) (Live)");
    let one = live("Epitaph", 520_000, &cd, "GBCTX1600001");
    assert!(matches!(verdict(&one, &live("Epitaph - Live", 521_000, &other, "GBCTX1600099")), Verdict::Merge { .. }));
    let applause = live("Epitaph - Live", 524_500, &other, "GBCTX1600099");
    assert!(matches!(verdict(&one, &applause), Verdict::Merge { .. }), "cut elsewhere in the applause");
    let evening = album("Live in Chicago");
    assert_eq!(verdict(&one, &live("Epitaph - Live", 524_000, &evening, "GBCTX1600001x")), Verdict::Distinct);
    let studio = live("Epitaph", 520_000, &album("In the Court of the Crimson King"), "GBCTX6900001");
    assert_eq!(verdict(&studio, &live("Epitaph - Live", 520_000, &other, "GBCTX1600099")), Verdict::Distinct);
}

/// Bandcamp tells no length, and one source or the other writes "(Live)" behind the album.
#[test]
fn a_concert_without_lengths_is_one_whichever_name_says_live() {
    let on_stage = |title: &str, ms, name: &str, types: Vec<SecondaryType>| {
        let says = AlbumSays { types, ..album(name) };
        RecordingFacts { heard_on: HeardOn::of(&[says]), ..on(title, ms, name) }
    };
    let typed = on_stage("Epitaph", Some(520_000), "Radical Harbour", vec![SecondaryType::Live]);
    let named = on_stage("Epitaph - Live", None, "Radical Harbour (Live)", Vec::new());
    assert!(matches!(verdict(&typed, &named), Verdict::Merge { .. }));
    let elsewhere = on_stage("Epitaph - Live", None, "Live in Chicago", Vec::new());
    assert_eq!(verdict(&typed, &elsewhere), Verdict::Distinct);
    let studio = on("Epitaph", Some(520_000), "Radical Harbour");
    assert_eq!(verdict(&studio, &named), Verdict::Distinct, "the studio album of that name");
}

#[test]
fn a_song_of_no_known_album_is_not_ruled_out_beside_a_live_one() {
    let concert = only_on("Red", 388_000, &[album("Live in Toronto")]);
    assert!(matches!(verdict(&concert, &only_on("Red", 384_500, &[])), Verdict::Review { .. }));
    assert_eq!(verdict(&concert, &only_on("Red", 360_000, &[])), Verdict::Distinct);
}

#[test]
fn one_regular_album_makes_a_recording_regular() {
    let hits = album("Greatest Hits");
    assert_eq!(HeardOn::of(std::slice::from_ref(&hits)), HeardOn::Compilations);
    assert_eq!(HeardOn::of(&[hits, album("Hounds of Love")]), HeardOn::Regular);
    assert_eq!(HeardOn::of(&[album("Live in Paris")]), HeardOn::Live);
    assert_eq!(HeardOn::of(&[]), HeardOn::Unknown);
    assert_eq!(HeardOn::of(&[AlbumSays::default()]), HeardOn::Unknown);
    assert_eq!(HeardOn::of(&[AlbumSays::default(), album("Live in Paris")]), HeardOn::Live);
}

fn group(title: &str, recordings: &[i64]) -> GroupFacts {
    GroupFacts {
        mbid: None,
        artists: vec![1],
        lead: Some(1),
        title: Title::parse(title),
        short: Title::parse(title),
        recordings: recordings.to_vec(),
        lengths_ms: vec![Some(200_000); recordings.len()],
        self_titled: false,
        stand_in: false,
    }
}

/// The name of a self-titled album is only the band's: another album of it may be "the deluxe edition".
#[test]
fn an_album_called_like_its_artist_needs_more_than_its_name() {
    let own = |title: &str, songs: &[i64]| GroupFacts { self_titled: true, ..group(title, songs) };
    let (first, deluxe) = (own("The Lanterns", &[1, 2]), own("The Lanterns (Deluxe Edition)", &[3, 4]));
    assert!(matches!(judge_groups(&first, &deluxe).0, Verdict::Review { .. }));
    assert!(matches!(judge_groups(&deluxe, &first).0, Verdict::Review { .. }));
    let shares = own("The Lanterns (Deluxe Edition)", &[2, 3]);
    assert!(matches!(judge_groups(&first, &shares).0, Verdict::Merge { .. }), "a song in common");
    let known = |g: &GroupFacts| GroupFacts { mbid: Some("m".into()), ..g.clone() };
    assert!(matches!(judge_groups(&known(&first), &known(&deluxe)).0, Verdict::Merge { .. }), "one record");
}

/// A stream's album without an album artist is by its song's artists, guests too.
#[test]
fn a_guest_in_the_credit_makes_no_second_album_of_the_same_songs() {
    let judge = |a: &GroupFacts, b: &GroupFacts| {
        let one = judge_groups(a, b).0;
        assert_eq!(one, judge_groups(b, a).0, "symmetric");
        one
    };
    let by = |artists: &[i64], g: GroupFacts| GroupFacts { artists: artists.to_vec(), ..g };
    let album = group("Lanterns", &[1, 2, 3, 4]);
    assert!(matches!(judge(&album, &by(&[1, 2], group("Lanterns", &[3]))), Verdict::Merge { .. }));
    for (other, why) in [
        (by(&[1, 2], group("Lanterns", &[9])), "no song of both, and no question"),
        (by(&[1, 2], group("Lanterns", &[3, 9])), "one song of both, one of its own"),
        (by(&[1, 2], group("Lanterns (Live)", &[1, 2, 3])), "another version"),
        (by(&[1, 2], group("Harbour", &[1, 2, 3, 4])), "another name"),
        (GroupFacts { lead: Some(2), ..by(&[1, 2], group("Lanterns", &[3])) }, "another artist's"),
    ] {
        assert_eq!(judge(&album, &other), Verdict::Distinct, "{why}");
    }
    let (ana, leo) = (by(&[1, 2], group("Lanterns", &[1])), by(&[1, 3], group("Lanterns", &[1])));
    assert_eq!(judge(&ana, &leo), Verdict::Distinct);
    assert!(album_guests_disagree(&ana, &leo) && !album_guests_disagree(&ana, &album));
}

#[test]
fn what_a_shop_prints_behind_an_albums_name_makes_no_second_one() {
    let printed = |title: &str, songs: &[i64]| GroupFacts { short: Title::parse("Lanterns"), ..group(title, songs) };
    let plain = group("Lanterns", &[1, 2, 3]);
    for title in ["Lanterns - EP", "Lanterns (Original Soundtrack)"] {
        assert!(matches!(judge_groups(&plain, &printed(title, &[1, 2])).0, Verdict::Merge { .. }), "{title}");
        assert_eq!(judge_groups(&plain, &printed(title, &[1])).0, Verdict::Distinct, "{title}: a third of it");
        assert_eq!(judge_groups(&plain, &printed(title, &[8, 9])).0, Verdict::Distinct, "{title}: no question");
    }
    let (ep, single) = (printed("Lanterns - EP", &[1]), printed("Lanterns - Single", &[1]));
    assert_eq!(judge_groups(&ep, &single).0, Verdict::Distinct);
    assert!(matches!(judge_groups(&single, &printed("Lanterns (Single)", &[1])).0, Verdict::Merge { .. }));
}

/// The inbox of 2026-12-23: 29 questions, 21 of them an upload beside the album or single of its name.
#[test]
fn an_upload_filed_alone_is_no_album_to_ask_about() {
    let long = |g: GroupFacts, ms: Option<u64>| GroupFacts { lengths_ms: vec![ms], ..g };
    let upload = |title: &str, ms| GroupFacts { stand_in: true, ..long(group(title, &[9]), ms) };
    let album = GroupFacts { mbid: Some("m".into()), ..long(group("Paper Moon", &[1]), Some(240_000)) };
    let judge = |a: &GroupFacts, b: &GroupFacts| {
        let one = judge_groups(a, b).0;
        assert_eq!(one, judge_groups(b, a).0, "symmetric");
        one
    };
    assert_eq!(judge(&album, &upload("Paper Moon", Some(169_000))), Verdict::Distinct);
    assert_eq!(judge(&album, &upload("Paper Moon (Deluxe Edition)", Some(169_000))), Verdict::Distinct);
    // It may be the album's song under another credit: a person tells.
    assert!(matches!(judge(&album, &upload("Paper Moon", Some(241_000))), Verdict::Review { .. }));
    assert!(matches!(judge(&album, &upload("Paper Moon", None)), Verdict::Review { .. }));
    let edition = upload("Paper Moon (Deluxe Edition)", Some(241_000));
    assert!(matches!(judge(&album, &edition), Verdict::Review { .. }), "its word makes it no edition");
    // The same song after all: one recording.
    let same = GroupFacts { recordings: vec![1], ..upload("Paper Moon", Some(240_000)) };
    assert!(matches!(judge(&album, &same), Verdict::Merge { .. }));
    // An album of its own is asked about as ever.
    let other = long(group("Paper Moon", &[5]), Some(169_000));
    assert!(matches!(judge(&album, &other), Verdict::Review { .. }));
}

#[test]
fn editions_group_on_edition_words_or_shared_recordings() {
    let plain = group("Meliora", &[1, 2]);
    assert!(matches!(judge_groups(&plain, &group("Meliora (Deluxe Edition)", &[8, 9])).0, Verdict::Merge { .. }));
    let live = group("Radical Action (Live)", &[5]);
    assert_eq!(judge_groups(&group("Radical Action", &[6]), &live).0, Verdict::Distinct);
    for other in ["Meliora (Dark Remix)", "Meliora (Taylor's Version)", "Meliora (Acoustic Version)"] {
        assert_eq!(judge_groups(&plain, &group(other, &[7])).0, Verdict::Distinct, "{other}");
    }
    let remixed = group("Meliora (2004 Remix / Expanded Edition)", &[7]);
    assert!(matches!(judge_groups(&plain, &remixed).0, Verdict::Merge { .. }), "an edition, remixed");
    assert!(matches!(judge_groups(&group("Radical Action", &[5]), &live).0, Verdict::Merge { .. }));
    assert!(
        matches!(judge_groups(&group("Peter Gabriel", &[1]), &group("Peter Gabriel", &[2])).0, Verdict::Review { .. }),
        "two plain equal titles: ask"
    );
    let mut a = group("Meliora", &[1]);
    let mut b = group("Meliora (Deluxe Edition)", &[1]);
    a.mbid = Some("g1".into());
    b.mbid = Some("g2".into());
    assert_eq!(judge_groups(&a, &b).0, Verdict::Distinct);
}
