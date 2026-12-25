//! When two artists whose names differ only in how they are written are one.
//!
//! The library finds an artist by [`NameKey`], which keeps accents and word breaks: two people may be told
//! apart by nothing else. So one source's "Joaquín" and another's "Joaquin" make two rows. Here they are
//! compared again, by a name without either, and joined where something besides the name says so. The same
//! words in another order ("Bach, Johann Sebastian"), or with another "and" between them ("Fito & Fitipaldis",
//! "Fito y Fitipaldis"), are alike too, but are never a question by themselves:
//!
//! 1. MusicBrainz has one artist for both (its id in a tag, or found by an album's track list or an ISRC,
//!    never by name). Names that aren't alike ("Rhapsody", "Rhapsody of Fire") are a question then: an
//!    album's list may credit another person than the file. It is none when MusicBrainz lists both names for
//!    that artist (a former name, another script);
//! 2. two different ones there → two artists;
//! 3. a song of one title and length ([`REVIEW_LENGTH_MS`]), or an album of one title, by both. An album
//!    called like the artist or a "Greatest Hits" is no such sign. It tells as much of two names that aren't
//!    alike when MusicBrainz lists one of them for the artist called the other;
//! 4. MusicBrainz knows one of them, lists the other's name for it, and the two names are in different scripts
//!    ("加藤達也", "Tatsuya Kato") → one artist. The name must be long enough to be somebody's own ([`tells_whom`]),
//!    and one that another artist here goes by too is left out before ([`ArtistFacts::goes_by`]);
//! 5. one page at YouTube Music for both: in different scripts → one artist, as it writes a name in the
//!    language it is asked in; otherwise a question;
//! 6. none of it, and the names differ only in accents → a question; also in word breaks ("Band à Part", "The
//!    Bandapart") → nothing.
//!
//! An artist a person told apart by a remark ("the US grunge band") is only itself.

use unicode_normalization::UnicodeNormalization;

use crate::identity::{Evidence, REVIEW_LENGTH_MS, Verdict};
use crate::key::NameKey;
use crate::source::Source;
use crate::title::{Title, names_compilation};

/// An artist's name without accents, in words.
fn unmarked(name: &str) -> String {
    let marks = '\u{300}'..='\u{36f}';
    NameKey::artist(name).as_str().nfd().filter(|c| !marks.contains(c)).nfc().collect()
}

/// An artist's name without accents or word breaks: what is compared, never how one is found.
pub fn loose_name(name: &str) -> String {
    unmarked(name).split(' ').collect()
}

/// The words of an artist's name in one order, without what joins them; empty for a name of one word.
pub fn words_of(name: &str) -> String {
    const BETWEEN: [&str; 6] = ["and", "y", "e", "et", "und", "the"];
    let whole = unmarked(name);
    let last = whole.split(' ').count() - 1;
    let words = whole.split(' ').enumerate().filter(|(i, w)| *i == 0 || *i == last || !BETWEEN.contains(w));
    let mut words: Vec<&str> = words.map(|(_, w)| w).collect();
    words.sort_unstable();
    if words.len() < 2 { String::new() } else { words.join(" ") }
}

/// What the library knows about one artist.
#[derive(Debug, Clone, Default)]
pub struct ArtistFacts {
    pub names: Vec<String>,
    /// Its MusicBrainz id, and those it was found to have by more than its name.
    pub mbids: Vec<String>,
    /// The names MusicBrainz lists for each of those ids that another artist here has too.
    pub listed: Vec<(String, Vec<String>)>,
    /// The names MusicBrainz lists for its ids as its own (no search hint), but for those another artist here has.
    pub goes_by: Vec<String>,
    /// Its pages at YouTube Music.
    pub pages: Vec<String>,
    /// A person wrote what tells it from another of its name.
    pub told_apart: bool,
    /// The title cores and lengths of what it is credited on.
    pub songs: Vec<(String, Option<u64>)>,
    /// The title cores of its albums ([`tells_an_album`]).
    pub albums: Vec<String>,
}

/// The core of an album's title, where it says which album it is, whoever made it.
pub fn tells_an_album(title: &str, artists: &[String]) -> Option<String> {
    let core = Title::parse(title).core_key().into_string();
    let name = loose_name(&core);
    let of_the_artist = artists.iter().any(|a| loose_name(a) == name);
    (!core.is_empty() && !of_the_artist && !names_compilation(title)).then_some(core)
}

fn any_in_common(a: &[String], b: &[String], key: fn(&str) -> String) -> bool {
    let theirs: Vec<String> = b.iter().map(|n| key(n)).filter(|k| !k.is_empty()).collect();
    a.iter().any(|n| theirs.contains(&key(n)))
}

/// How many songs of `a` are as long as one of `b` of the same title.
fn songs_in_common(a: &ArtistFacts, b: &ArtistFacts) -> usize {
    let close = |x: Option<u64>, y: Option<u64>| x.zip(y).is_some_and(|(x, y)| x.abs_diff(y) <= REVIEW_LENGTH_MS);
    let of_b = |title: &str, ms| b.songs.iter().any(|(t, other)| t == title && close(ms, *other));
    a.songs.iter().filter(|(title, ms)| !title.is_empty() && of_b(title, *ms)).count()
}

/// Whether MusicBrainz's artist `mbid` goes by a name of each.
fn listed_as_both(mbid: &str, a: &ArtistFacts, b: &ArtistFacts) -> bool {
    let listed = a.listed.iter().chain(&b.listed).find(|(id, _)| id == mbid);
    listed.is_some_and(|(_, names)| {
        any_in_common(&a.names, names, loose_name) && any_in_common(&b.names, names, loose_name)
    })
}

/// Written in Latin letters only.
fn latin(name: &str) -> bool {
    !name.chars().any(|c| c.is_alphabetic() && u32::from(c) > 0x24f)
}

/// Every name of one is in Latin letters and none of the other's is.
fn in_two_scripts(a: &ArtistFacts, b: &ArtistFacts) -> bool {
    let all = |x: &ArtistFacts, yes: bool| !x.names.is_empty() && x.names.iter().all(|n| latin(n) == yes);
    (all(a, true) && all(b, false)) || (all(a, false) && all(b, true))
}

/// Whether a name is likely one artist's only: a first and a last name, or a long word; three characters of a
/// script that writes words with one or two. "Kato" and "花" are many people's.
fn tells_whom(name: &str) -> bool {
    let letters = loose_name(name).chars().count();
    if latin(name) { letters >= 10 || (letters >= 6 && name.split_whitespace().count() >= 2) } else { letters >= 3 }
}

/// The name of `other`, whom MusicBrainz doesn't know, that it lists for `known`.
fn listed_name<'a>(known: &ArtistFacts, other: &'a ArtistFacts) -> Option<&'a String> {
    let listed = |n: &&String| {
        let name = loose_name(n);
        tells_whom(n) && known.goes_by.iter().any(|g| loose_name(g) == name)
    };
    if other.mbids.is_empty() { other.names.iter().find(listed) } else { None }
}

/// The name of `other` that MusicBrainz lists for `known`, however many are called so.
fn also_called<'a>(known: &ArtistFacts, other: &'a ArtistFacts) -> Option<&'a String> {
    let listed: Vec<String> = known.goes_by.iter().map(|n| loose_name(n)).collect();
    other.names.iter().find(|n| listed.contains(&loose_name(n)))
}

/// What a source's names for one artist say of these two, of whom MusicBrainz knows one at most.
fn told_by_a_name(a: &ArtistFacts, b: &ArtistFacts, alike: bool) -> Option<(Verdict, Vec<Evidence>)> {
    let scripts = in_two_scripts(a, b);
    if scripts && let Some(name) = listed_name(a, b).or_else(|| listed_name(b, a)) {
        let says = Evidence::Claim { source: Source::MusicBrainz, value: name.clone() };
        return Some((Verdict::Merge { confidence: 0.9 }, vec![says]));
    }
    a.pages.iter().find(|p| b.pages.contains(p))?;
    let says = Evidence::Claim { source: Source::YouTubeMusic, value: b.names.first().cloned().unwrap_or_default() };
    let sure = scripts || alike;
    let verdict = if sure { Verdict::Merge { confidence: 0.9 } } else { Verdict::Review { confidence: 0.7 } };
    Some((verdict, vec![says]))
}

/// Are these two one artist? (Rules in the module docs.)
pub fn judge_artists(a: &ArtistFacts, b: &ArtistFacts) -> (Verdict, Vec<Evidence>) {
    const NO: (Verdict, Vec<Evidence>) = (Verdict::Distinct, Vec::new());
    let alike = any_in_common(&a.names, &b.names, loose_name) || any_in_common(&a.names, &b.names, words_of);
    if a.told_apart || b.told_apart {
        return NO;
    }
    if let Some(value) = a.mbids.iter().find(|m| b.mbids.contains(m)) {
        let verdict = if alike || listed_as_both(value, a, b) {
            Verdict::Merge { confidence: 0.97 }
        } else {
            Verdict::Review { confidence: 0.8 }
        };
        return (verdict, vec![Evidence::Mbid { value: value.clone() }]);
    }
    if !a.mbids.is_empty() && !b.mbids.is_empty() {
        return NO;
    }
    if let Some(said) = told_by_a_name(a, b, alike) {
        return said;
    }
    let text = if alike {
        Evidence::Text { core: a.names.first().map(|n| loose_name(n)).unwrap_or_default() }
    } else if let Some(value) = also_called(a, b).or_else(|| also_called(b, a)) {
        Evidence::Claim { source: Source::MusicBrainz, value: value.clone() }
    } else {
        return NO;
    };
    let songs = songs_in_common(a, b);
    if songs > 0 {
        return (Verdict::Merge { confidence: 0.9 }, vec![text, Evidence::SharedRecordings { count: songs }]);
    }
    if a.albums.iter().any(|t| b.albums.contains(t)) {
        return (Verdict::Merge { confidence: 0.9 }, vec![text, Evidence::AlbumTitle]);
    }
    if any_in_common(&a.names, &b.names, unmarked) {
        return (Verdict::Review { confidence: 0.6 }, vec![text]);
    }
    NO
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artist(name: &str, songs: &[(&str, u64)]) -> ArtistFacts {
        let songs = songs.iter().map(|(t, ms)| (Title::parse(t).core_key().into_string(), Some(*ms))).collect();
        ArtistFacts { names: vec![name.into()], songs, ..ArtistFacts::default() }
    }

    fn known(a: ArtistFacts, mbid: &str) -> ArtistFacts {
        ArtistFacts { mbids: vec![mbid.into()], ..a }
    }

    fn judge(a: &ArtistFacts, b: &ArtistFacts) -> Verdict {
        let one = judge_artists(a, b).0;
        assert_eq!(one, judge_artists(b, a).0, "symmetric");
        one
    }

    #[test]
    fn a_loose_name_has_no_accents_or_breaks() {
        for (a, b) in
            [("Los Fároles", "los faroles"), ("KV/DC", "KVDC"), ("The Lánterns", "Lanterns"), ("加藤 花", "加藤花")]
        {
            assert_eq!(loose_name(a), loose_name(b));
        }
        assert_ne!(loose_name("ガス"), loose_name("カス"), "another letter, not an accent");
    }

    #[test]
    fn a_song_or_an_album_of_both_makes_them_one() {
        let (a, b) =
            (artist("Los Fároles", &[("Marea", 200_000)]), artist("Los Faroles", &[("Marea (Remastered)", 201_500)]));
        assert!(matches!(judge(&a, &b), Verdict::Merge { .. }));
        assert!(matches!(judge(&artist("LosFaroles", &[("Marea", 200_000)]), &a), Verdict::Merge { .. }));
        let other = artist("Los Faroles", &[("Marea", 260_000)]);
        assert!(matches!(judge(&a, &other), Verdict::Review { .. }), "a common title of another length");
        let on = |a: &ArtistFacts, album: &str| ArtistFacts {
            albums: tells_an_album(album, &a.names).into_iter().collect(),
            ..a.clone()
        };
        assert!(matches!(judge(&on(&a, "Puerto"), &on(&other, "Puerto (Deluxe)")), Verdict::Merge { .. }));
        for nothing in ["Greatest Hits", "Los Fároles"] {
            assert!(matches!(judge(&on(&a, nothing), &on(&other, nothing)), Verdict::Review { .. }), "{nothing}");
        }
    }

    #[test]
    fn musicbrainz_decides_first() {
        let (a, b) = (artist("Los Fároles", &[("Marea", 200_000)]), artist("Los Faroles", &[("Marea", 200_000)]));
        assert_eq!(judge(&known(a.clone(), "x"), &known(b, "y")), Verdict::Distinct);
        let bare = artist("Los Faroles", &[]);
        assert!(matches!(judge(&known(a.clone(), "x"), &known(bare, "x")), Verdict::Merge { .. }));
        let renamed = artist("Los Faroles del Puerto", &[]);
        let (a, renamed) = (known(a, "x"), known(renamed, "x"));
        assert!(matches!(judge(&a, &renamed), Verdict::Review { .. }), "another name");
        let listing = |id: &str, names: &[&str]| ArtistFacts {
            listed: vec![(id.into(), names.iter().map(|n| (*n).to_owned()).collect())],
            ..a.clone()
        };
        let both = ["Los Faroles", "Los Fároles del Puerto"];
        assert!(matches!(judge(&listing("x", &both), &renamed), Verdict::Merge { .. }), "MusicBrainz knows both");
        assert!(matches!(judge(&listing("x", &both[..1]), &renamed), Verdict::Review { .. }), "only the one");
        assert!(matches!(judge(&listing("y", &both), &renamed), Verdict::Review { .. }), "somebody else's names");
    }

    #[test]
    fn a_name_musicbrainz_lists_in_another_script_is_the_same_artist() {
        let listing =
            |name: &str, lists: &str| ArtistFacts { goes_by: vec![lists.into()], ..known(artist(name, &[]), "x") };
        let one = |a: &ArtistFacts, b: &str| matches!(judge(a, &artist(b, &[])), Verdict::Merge { .. });
        assert!(one(&listing("加藤達也", "Tatsuya Kato"), "Tatsuya Katō"));
        assert!(one(&listing("Yoko Shimomura", "下村陽子"), "下村 陽子"));
        assert!(one(&listing("Molchat Doma", "Молчат Дома"), "молчат дома"));
        assert!(!one(&listing("加藤達也", "Tatsuya Kato"), "Tatsuya Sato"), "not a name of theirs");
        assert!(!one(&listing("加藤", "Kato"), "Kato"), "many are called so");
        assert!(!one(&listing("The Somebodies", "Some Body Else"), "Some Body Else"), "one script says less");
        let other = known(artist("Tatsuya Kato", &[]), "y");
        assert_eq!(judge(&listing("加藤達也", "Tatsuya Kato"), &other), Verdict::Distinct, "MusicBrainz knows two");
    }

    #[test]
    fn one_page_at_youtube_music_is_one_artist_in_two_scripts() {
        let paged = |name: &str, page: &str| ArtistFacts { pages: vec![page.into()], ..artist(name, &[]) };
        let (own, english) = (paged("牛尾憲輔", "UCushio"), paged("kensuke ushio", "UCushio"));
        assert!(matches!(judge(&own, &english), Verdict::Merge { .. }));
        assert_eq!(judge(&own, &paged("kensuke ushio", "UCother")), Verdict::Distinct);
        assert!(matches!(judge(&paged("agraph", "UCushio"), &english), Verdict::Review { .. }), "another name");
        assert_eq!(judge(&known(own.clone(), "x"), &known(english.clone(), "y")), Verdict::Distinct);
        let told = ArtistFacts { told_apart: true, ..own };
        assert_eq!(judge(&told, &english), Verdict::Distinct, "a person said so");
    }

    #[test]
    fn the_same_words_otherwise_joined_need_a_song_of_both() {
        for (a, b) in [
            ("Johann Sebastián Farol", "Farol, Johann Sebastian"),
            ("Kato Hana", "Hana Kato"),
            ("Marea & Niebla", "Marea y Niebla"),
            ("Leo and the Lanterns", "Leo & Lanterns"),
        ] {
            let by = |name: &str| artist(name, &[("Harbour", 200_000)]);
            assert!(matches!(judge(&by(a), &by(b)), Verdict::Merge { .. }), "{a} / {b}");
            assert_eq!(judge(&by(a), &artist(b, &[("Harbour", 260_000)])), Verdict::Distinct, "{a} / {b}: no question");
            let one = |name: &str| known(artist(name, &[]), "x");
            assert!(matches!(judge(&one(a), &one(b)), Verdict::Merge { .. }), "{a} / {b}: MusicBrainz has one");
            assert_eq!(judge(&known(by(a), "x"), &known(by(b), "y")), Verdict::Distinct, "{a} / {b}: it has two");
        }
        let by = |name: &str| artist(name, &[("Harbour", 200_000)]);
        for (a, b) in [("Ana Leo", "Ana Marta"), ("Leo", "Leo Leo"), ("The Lanterns", "Lanterns and Leo")] {
            assert_eq!(judge(&by(a), &by(b)), Verdict::Distinct, "{a} / {b}");
        }
    }

    #[test]
    fn a_former_name_musicbrainz_lists_is_the_same_artist_with_a_song_of_both() {
        let songs = [("Harbour", 200_000)];
        let now = ArtistFacts { goes_by: vec!["Los Faroles".into()], ..known(artist("Marea Alta", &songs), "x") };
        assert!(matches!(judge(&now, &artist("Los Fároles", &songs)), Verdict::Merge { .. }));
        assert_eq!(judge(&now, &artist("Los Fároles", &[("Harbour", 260_000)])), Verdict::Distinct, "by a name alone");
        assert_eq!(judge(&now, &artist("Los Niños", &songs)), Verdict::Distinct, "not a name of theirs");
        assert_eq!(judge(&now, &known(artist("Los Fároles", &songs), "y")), Verdict::Distinct, "MusicBrainz has two");
    }

    #[test]
    fn a_name_alone_joins_nobody() {
        assert!(matches!(judge(&artist("Los Fároles", &[]), &artist("Los Faroles", &[])), Verdict::Review { .. }));
        assert_eq!(judge(&artist("Far Oles", &[]), &artist("The Faroles", &[])), Verdict::Distinct);
        assert_eq!(judge(&artist("Leo", &[("Marea", 1)]), &artist("Ana", &[("Marea", 1)])), Verdict::Distinct);
        let told = ArtistFacts { told_apart: true, ..artist("Los Faroles", &[("Marea", 200_000)]) };
        assert_eq!(judge(&told, &artist("Los Fároles", &[("Marea", 200_000)])), Verdict::Distinct);
    }
}
