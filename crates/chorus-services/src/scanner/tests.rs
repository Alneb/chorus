use lofty::tag::TagType;

use super::*;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn join_phrases_come_from_the_display_string() {
    let c = credit(&names(&["Daft Punk feat. Pharrell Williams"]), &names(&["Daft Punk", "Pharrell Williams"]), &[]);
    assert_eq!(c[0].join, " feat. ");
    assert_eq!(c[1].join, "");
    // Names not found in order: fall back to ", " / " & ".
    let c = credit(&names(&["Various"]), &names(&["A", "B", "C"]), &[]);
    let joins: Vec<_> = c.iter().map(|p| p.join.as_str()).collect();
    assert_eq!(joins, [", ", " & ", ""]);
}

#[test]
fn hidden_work_in_progress_is_not_walked() {
    let dir = tempfile::tempdir().unwrap();
    let root = LibRoot::new(dir.path()).unwrap();
    std::fs::create_dir_all(dir.path().join("YT/.tuna-incoming")).unwrap();
    std::fs::write(dir.path().join("YT/.tuna-incoming/a.temp.opus"), b"x").unwrap();
    std::fs::write(dir.path().join("YT/b.opus"), b"x").unwrap();
    std::fs::write(dir.path().join("YT/cover.png"), b"x").unwrap();
    // Real album and band names that start with dots (regressions from the owner's library).
    std::fs::create_dir_all(dir.path().join("Metallica/...And Justice For All")).unwrap();
    std::fs::write(dir.path().join("Metallica/...And Justice For All/8.ogg"), b"x").unwrap();
    std::fs::create_dir_all(dir.path().join(".38 Special")).unwrap();
    std::fs::write(dir.path().join(".38 Special/a.mp3"), b"x").unwrap();
    let Walked { audio, errors, .. } = walk::walk(&root, &CancellationToken::new());
    assert_eq!(errors, Vec::<String>::new());
    let keys: Vec<_> = audio.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, [".38 Special/a.mp3", "Metallica/...And Justice For All/8.ogg", "YT/b.opus"]);
}

#[test]
fn a_change_worth_a_scan_is_a_library_file_or_a_folder() {
    let root = Path::new("/srv/music");
    let yes = |p: &str, e: Entry| assert!(watched(root, &root.join(p), e), "{p} ({e:?})");
    let no = |p: &str, e: Entry| assert!(!watched(root, &root.join(p), e), "{p} ({e:?})");
    for file in [
        "Artist/Album/01 Song.flac",
        "Artist/Album/01 Song.lrc",
        "Artist/Album/01 Song.txt",
        "Playlists/alneb/Evening.m3u8",
        "Playlists/alneb/Evening.xspf",
        ".38 Special/a.mp3",
        "Metallica/...And Justice For All/8.ogg",
    ] {
        yes(file, Entry::File);
    }
    // Folders whose names look like extensions (review of session 026, bug 2): moved in whole,
    // they arrive as one event, and the folder's kind decides, not its name.
    for folder in ["Artist/Vol. 2", "Metallica/St. Anger", "R.E.M.", "Metallica/...And Justice For All", "Bought"] {
        yes(folder, Entry::Dir);
        yes(folder, Entry::Gone);
    }
    for file in ["Artist/Album/notes.pdf", "Artist/Album/song.flac.lock", "Artist/Album/cover.jpg"] {
        no(file, Entry::File);
    }
    for hidden in ["Artist/.stfolder/something.flac", "YT/.tuna-incoming/a.temp.opus", ".DS_Store", "Artist/.git"] {
        no(hidden, Entry::File);
        no(hidden, Entry::Dir);
        no(hidden, Entry::Gone);
    }
}

#[test]
fn weak_separators_never_split_in_the_scanner() {
    for band in ["Simon & Garfunkel", "Black Country, New Road", "Fito y Fitipaldis"] {
        let c = credit(&names(&[band]), &[], &[]);
        assert_eq!(c.len(), 1, "{band}");
        assert_eq!(c[0].name, band);
    }
}

/// The Spotify downloads write collaborations as one "A; B" field (114 files).
#[test]
fn semicolon_credits_become_several_artists() {
    let c = credit(&names(&["Al Di Meola; John McLaughlin; Paco de Lucía"]), &[], &[]);
    let got: Vec<_> = c.iter().map(|p| (p.name.as_str(), p.join.as_str())).collect();
    assert_eq!(got, [("Al Di Meola", "; "), ("John McLaughlin", "; "), ("Paco de Lucía", "")]);
}

/// Two ARTIST fields and no ARTISTS (Vorbis files in the library do this).
#[test]
fn repeated_artist_fields_are_several_artists() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.push(lofty::tag::TagItem::new(ItemKey::TrackArtist, lofty::tag::ItemValue::Text("Alcalá Norte".into())));
    tag.push(lofty::tag::TagItem::new(ItemKey::TrackArtist, lofty::tag::ItemValue::Text("Sunny Wright IV".into())));
    let f = facts_from_tag(Some(&tag), &LibPath::existing("Sync/x.ogg").unwrap());
    let got: Vec<_> = f.artists.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(got, ["Alcalá Norte", "Sunny Wright IV"]);
}

#[test]
fn gaps_are_filled_from_the_path() {
    let rel = LibPath::existing("Sync/OSTs/Hollow Knight/1.04 - Dirtmouth.opus").unwrap();
    let f = facts_from_tag(None, &rel);
    assert_eq!(f.title, "1.04 - Dirtmouth");
    assert_eq!(f.album, "Hollow Knight");
    assert_eq!(f.artists[0].name, UNKNOWN_ARTIST);
}

/// The edition facts survive every container: the files of `CHORUS_TAGTEST_DIR` (see
/// rawtags' `every_format_keeps_unknown_keys`) carry `RELEASETYPE=album; soundtrack`,
/// `MEDIA=Digital Media`, `BARCODE` and a disc number.
#[test]
#[ignore = "needs converted test files"]
fn edition_facts_in_every_format() {
    let dir = std::env::var("CHORUS_TAGTEST_DIR").expect("CHORUS_TAGTEST_DIR");
    for e in std::fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
        let p = e.path();
        let Ok(tagged) = lofty::read_from_path(&p) else { continue };
        let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
        let f = facts_from_tag(tag, &LibPath::existing("Sync/x").unwrap());
        let ed = &f.edition;
        println!(
            "{}: {:?} {:?} {:?} {:?} {:?} disc {:?}",
            p.display(),
            ed.date,
            ed.primary_type,
            ed.secondary_types,
            ed.media,
            ed.barcode,
            f.disc
        );
    }
}

/// G-245: several genre fields, and several genres in one field.
#[test]
fn genres_are_split_and_codes_dropped() {
    let mut tag = Tag::new(TagType::VorbisComments);
    for v in ["Dubstep; Ambient", "Pop/Rock", "17"] {
        tag.push(lofty::tag::TagItem::new(ItemKey::Genre, lofty::tag::ItemValue::Text(v.into())));
    }
    let f = facts_from_tag(Some(&tag), &LibPath::existing("Sync/x.ogg").unwrap());
    assert_eq!(f.genres, ["Dubstep", "Ambient", "Pop/Rock"]);
}

/// Who did what [G-190]: ID3's one frame for the words is the lyricist's.
#[test]
fn everybody_the_tags_name_is_read() {
    let named = |kind, items: &[(ItemKey, &str)]| {
        let mut tag = Tag::new(kind);
        for (key, who) in items {
            tag.push(lofty::tag::TagItem::new(*key, lofty::tag::ItemValue::Text((*who).into())));
        }
        let f = facts_from_tag(Some(&tag), &LibPath::existing("Sync/x").unwrap());
        f.people.into_iter().map(|(role, who)| (role, who.name)).collect::<Vec<_>>()
    };
    let one = |role, name: &str| (role, name.to_owned());
    let items = [(ItemKey::Producer, "Zoe; Ann"), (ItemKey::Composer, "Bach"), (ItemKey::Writer, "Bob")];
    let rest = [one(CreditRole::Producer, "Zoe"), one(CreditRole::Producer, "Ann")];
    for (kind, words) in [(TagType::Id3v2, CreditRole::Lyricist), (TagType::VorbisComments, CreditRole::Writer)] {
        let got = named(kind, &items);
        assert_eq!(got[..2], [one(CreditRole::Composer, "Bach"), one(words, "Bob")], "{kind:?}");
        assert_eq!(got[2..], rest, "{kind:?}");
    }
    assert_eq!(named(TagType::VorbisComments, &[]), []);
}

/// Slice 5: the release's facts as taggers write them (Picard's field names).
#[test]
fn edition_facts_from_tags() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::TrackTitle, "Tubular Bells – Part One".into());
    tag.insert_text(ItemKey::ReleaseDate, "1973-05-25".into());
    tag.insert_text(ItemKey::Year, "2009".into());
    tag.insert_text(ItemKey::MusicBrainzReleaseType, "album; live".into());
    tag.insert_text(ItemKey::ReleaseCountry, "gb".into());
    tag.insert_text(ItemKey::Barcode, "5012345678900".into());
    tag.insert_text(ItemKey::OriginalMediaType, "12\" Vinyl".into());
    tag.insert_text(ItemKey::SetSubtitle, "Side one".into());
    tag.insert_text(ItemKey::MusicBrainzReleaseGroupId, "6f0d7d8f-1111-4222-8333-944455566677".into());
    let f = facts_from_tag(Some(&tag), &LibPath::existing("ORIGINALS/x.flac").unwrap());
    let e = f.edition;
    assert_eq!(e.date.map(|d| d.to_string()).as_deref(), Some("1973-05-25"), "the release date wins over YEAR");
    assert_eq!(
        (e.primary_type, e.secondary_types),
        (Some(release::PrimaryType::Album), vec![release::SecondaryType::Live])
    );
    assert_eq!((e.country.as_deref(), e.barcode.as_deref()), (Some("GB"), Some("5012345678900")));
    assert_eq!((e.media, e.disc_title.as_deref()), (Some(release::MediumFormat::Vinyl), Some("Side one")));
    assert!(e.group_mbid.is_some());
}

#[test]
fn vinyl_numbers_are_kept_as_printed() {
    let read = |s: &str| {
        let mut tag = Tag::new(TagType::VorbisComments);
        tag.insert_text(ItemKey::TrackNumber, s.into());
        let f = facts_from_tag(Some(&tag), &LibPath::existing("Sync/x.ogg").unwrap());
        (f.track, f.edition.number)
    };
    for (tag, track, number) in [
        ("A1", None, Some("A1")),
        ("b12/14", None, Some("B12")),
        ("AA", None, Some("AA")),
        ("12b", Some(12), Some("12B")),
        ("3/12", Some(3), None),
        ("Track 3", None, None),
        ("A123", None, None),
    ] {
        assert_eq!(read(tag), (track, number.map(str::to_owned)), "{tag}");
    }
}

#[test]
fn numbers_and_years_in_their_usual_shapes() {
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.insert_text(ItemKey::TrackTitle, " Archangel ".into());
    tag.insert_text(ItemKey::TrackArtist, "Burial".into());
    tag.insert_text(ItemKey::Composer, "William Bevan".into());
    tag.insert_text(ItemKey::TrackNumber, "02/13".into());
    tag.insert_text(ItemKey::DiscNumber, "1".into());
    tag.insert_text(ItemKey::RecordingDate, "2007-10-29".into());
    tag.insert_text(ItemKey::Isrc, "GB-DCB-07-00002".into());
    let rel = LibPath::existing("Sync/x.ogg").unwrap();
    let f = facts_from_tag(Some(&tag), &rel);
    assert_eq!(f.title, "Archangel");
    assert_eq!((f.disc, f.track, f.edition.date.map(release::PartialDate::year)), (Some(1), Some(2), Some(2007)));
    assert_eq!(f.isrcs.iter().map(Isrc::as_str).collect::<Vec<_>>(), ["GBDCB0700002"]);
    assert_eq!(f.album_artists[0].name, "Burial"); // no album artist tag → track artist
}
