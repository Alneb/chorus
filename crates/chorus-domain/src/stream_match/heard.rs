//! Whether the song a text is linked to is the one that was heard (docs/design/SCROBBLES.md §"Doubtful
//! links"). The names, the album and the length settle it one way or the other for most; only what they
//! leave open is worth a person's time.

use std::collections::BTreeSet;

use super::composer::{album_tells, other_players, people};
use super::text::roman_words;
use super::titles::{contained, credit_parts, same_words, says_music, sim, work_key};
use super::{
    NameEvidence, Offer, OfferKind, SongOrigin, Wanted, same_artist_with, same_but_for_script, same_title, score_with,
    text_key, wanted_version,
};
use crate::listen::ListenText;
use crate::matching::{self, Candidate, LENGTH_GRACE_MS, LENGTH_VETO_MS};
use crate::title::{RecordingVersion as Is, Title, mentions_live};
use crate::upload::is_number;

/// What the names, the album and the length say of a text and a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// The song that was heard, however it is written.
    Same,
    /// Another song, or another take of it.
    Another,
    /// They don't tell.
    Unsure,
}

/// How two titles of one song compare as takes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Take {
    Same,
    Another,
    Unsure,
}

/// Words this alike beside other numbers are one name: "1 PM (Snow)" and "4 PM (Snowy)".
const ALIKE: f64 = 0.6;

/// A text and the song it is linked to.
struct Pair<'a> {
    text: &'a ListenText,
    song: &'a Candidate,
    names: &'a dyn NameEvidence,
    /// Every name of an artist or album on either side, for the titles that say them too.
    credits: Vec<String>,
    /// As long as each other.
    near: bool,
    /// Both name one album, whatever its edition.
    on_it: bool,
}

/// Judge whether `song` is what `text` says was heard. `names`: what else the artists are called.
pub fn heard(text: &ListenText, song: &Candidate, names: &dyn NameEvidence) -> Heard {
    let apart = text.duration.zip(song.length).filter(|(a, b)| a.0 > 0 && b.0 > 0).map(|(a, b)| a.0.abs_diff(b.0));
    let far = apart.is_some_and(|by| by > LENGTH_VETO_MS);
    let mut credits = vec![text.artist().to_owned(), song.artist.clone()];
    credits.extend(credit_parts(text.artist()).into_iter().chain(credit_parts(&song.artist)));
    credits.extend(text.release().into_iter().map(str::to_owned).chain(song.releases.iter().cloned()));
    let pair = Pair {
        text,
        song,
        names,
        credits,
        near: apart.is_some_and(|by| by <= LENGTH_GRACE_MS),
        on_it: same_album(text, &song.releases),
    };
    let longer = text.duration.zip(song.length).is_some_and(|(said, has)| said.0 > has.0);
    if far {
        // An app may count a page's or a whole album's length for a song. Its album can't be mistaken.
        return if longer && pair.on_it && pair.is_the_same() && !pair.sounds_otherwise() {
            Heard::Same
        } else {
            Heard::Another
        };
    }
    if pair.sounds_otherwise() {
        return if pair.near { Heard::Unsure } else { Heard::Another };
    }
    if matching::score(text, song).another_version {
        // "Harbour" and "Harbour (Live)" may be one album whose tags left the word out, or two.
        let one_name = pair.on_it && text.release().is_some_and(mentions_live);
        return if one_name { Heard::Unsure } else { Heard::Another };
    }
    if pair.is_the_same() {
        if pair.is_by_other_players() { Heard::Unsure } else { Heard::Same }
    } else if pair.is_another() {
        Heard::Another
    } else {
        Heard::Unsure
    }
}

/// Whether the text's album is one of `releases`, whatever its edition.
pub fn same_album(text: &ListenText, releases: &[String]) -> bool {
    text.release().map(album_name).is_some_and(|a| !a.is_empty() && releases.iter().any(|r| album_name(r) == a))
}

/// An album's name without its edition.
fn album_name(album: &str) -> String {
    text_key(Title::parse(album).core())
}

/// Without the numbers, and the numbers.
fn numbers_apart(title: &str) -> (String, Vec<String>) {
    let key = text_key(Title::parse(title).core());
    let (numbers, words): (Vec<&str>, Vec<&str>) =
        key.split(' ').partition(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()));
    (words.join(" "), numbers.into_iter().map(str::to_owned).collect())
}

/// One name with other numbers: "Phase 1" and "Phase 2". A number only one of them has says nothing.
fn only_numbers_differ(one: &str, other: &str) -> bool {
    let ((words, numbers), (their_words, their_numbers)) = (numbers_apart(one), numbers_apart(other));
    let lacks = |a: &[String], b: &[String]| a.iter().any(|n| !b.contains(n));
    lacks(&numbers, &their_numbers)
        && lacks(&their_numbers, &numbers)
        && (sim(&words, &their_words) >= ALIKE || contained(&words, &their_words))
}

/// Words that tell one sound of a song from another, by what they mean. Read only where one side says them and the
/// other doesn't: "Piano Man" is called so on both.
const SOUNDS: &[(&str, &[&str])] = &[
    ("mixed", &["remix", "rmx", "mashup", "bootleg", "rework"]),
    ("speed", &["slowed", "sped", "nightcore"]),
    ("cover", &["cover", "utau", "tribute", "karaoke", "backing"]),
    ("no voice", &["instrumental", "instrumentals"]),
    ("alternate", &["alternate", "outtake", "demo", "naked"]),
    ("long", &["extended", "maxi"]),
    ("session", &["session", "sessions"]),
    ("concert", &["directo"]),
    ("solo", &["solo"]),
    ("duo", &["duo", "duet"]),
    ("piano", &["piano"]),
    ("guitar", &["guitar"]),
    ("cello", &["cello", "celli", "cellos"]),
    ("violin", &["violin"]),
    ("flute", &["flute"]),
    ("orchestra", &["orchestral", "symphonic"]),
    ("chip", &["chiptune", "8bit"]),
    ("english", &["english", "inglés"]),
    ("japanese", &["japanese"]),
    ("spanish", &["spanish"]),
];

/// What `title` says of its sound.
fn sounds(title: &str) -> BTreeSet<&'static str> {
    let key = text_key(title);
    let words: Vec<&str> = key.split(' ').collect();
    let mut said: BTreeSet<&str> =
        SOUNDS.iter().filter(|(_, of)| of.iter().any(|w| words.contains(w))).map(|(what, _)| *what).collect();
    if title.contains("カバー") || title.contains("歌ってみた") {
        said.insert("cover");
    }
    said
}

/// Whether both say one word of their take that is no number: "Kite Remix" and "Remix by Kite".
fn share_a_word(one: &Title, other: &Title) -> bool {
    let theirs = other.take_words();
    one.take_words().iter().any(|w| theirs.contains(w) && !w.bytes().all(|b| b.is_ascii_digit()))
}

impl Pair<'_> {
    /// The song's titles with who plays it, and the other way round: an upload called "Star Quest - Tide"
    /// may have been read as "Star Quest" by "Tide".
    fn readings(&self) -> impl Iterator<Item = (&str, &str)> {
        let artist = self.song.artist.as_str();
        let titles = || self.song.titles.iter().map(String::as_str);
        titles().map(move |t| (t, artist)).chain(titles().map(move |t| (artist, t)))
    }

    /// One says how it sounds and nothing of the other does: "Tide (Guitar Version)" for "Tide", a remix, a cover.
    fn sounds_otherwise(&self) -> bool {
        let beside = |albums: &mut dyn Iterator<Item = &str>| albums.flat_map(sounds).collect::<BTreeSet<_>>();
        let (ours, our_album) = (sounds(self.text.title()), beside(&mut self.text.release().into_iter()));
        let their_albums = beside(&mut self.song.releases.iter().map(String::as_str));
        let lacks = |a: &BTreeSet<_>, b: &BTreeSet<_>, albums: &BTreeSet<_>| {
            a.iter().any(|w| !b.contains(w) && !albums.contains(w))
        };
        let titles = &self.song.titles;
        !titles.is_empty()
            && titles.iter().all(|t| {
                let theirs = sounds(t);
                lacks(&ours, &theirs, &their_albums) || lacks(&theirs, &ours, &our_album)
            })
    }

    fn same_title(&self, title: &str, who: &str) -> bool {
        let credits: Vec<String> = self.credits.iter().cloned().chain([who.to_owned()]).collect();
        same_title(self.text.title(), title, &credits)
    }

    fn take(&self, title: &str) -> Take {
        let (ours, theirs) = (Title::parse(self.text.title()), Title::parse(title));
        let plain = ours.version() == Is::Original && theirs.version() == Is::Original;
        if plain || text_key(self.text.title()) == text_key(title) || ours.is_the_remaster_of(&theirs) {
            return Take::Same;
        }
        let (ours_is, theirs_is) = (wanted_version(self.text.title(), self.text.release()), self.version_of(title));
        if ours_is == theirs_is {
            self.take_of_one_kind(&ours, &theirs)
        } else {
            self.take_of_two_kinds(ours_is, theirs_is)
        }
    }

    /// The version `title` is: its own, or a concert's when every album it is on says so.
    fn version_of(&self, title: &str) -> Is {
        let albums = &self.song.releases;
        match wanted_version(title, None) {
            Is::Original if !albums.is_empty() && albums.iter().all(|a| mentions_live(a)) => Is::Live,
            v => v,
        }
    }

    /// Two remixes, or two concerts: "Live in Lake Hall" is not "Live at the Mill".
    fn take_of_one_kind(&self, ours: &Title, theirs: &Title) -> Take {
        let (said, told) = (ours.take_words(), theirs.take_words());
        if self.near {
            Take::Same
        } else if !said.is_subset(&told) && !told.is_subset(&said) {
            Take::Another
        } else if self.on_it || share_a_word(ours, theirs) {
            Take::Same
        } else {
            Take::Unsure
        }
    }

    fn take_of_two_kinds(&self, ours: Is, theirs: Is) -> Take {
        let either = |v: Is| ours == v || theirs == v;
        // Nobody knows whether an album that isn't named is a concert.
        let album_unknown =
            ours == Is::Live && self.song.releases.is_empty() || theirs == Is::Live && self.text.release().is_none();
        if self.on_it && either(Is::Other) && either(Is::Original) {
            // The album's own mix is the mono or the stereo one.
            Take::Same
        } else if self.near || album_unknown || either(Is::Edit) || either(Is::Other) {
            // Many songs are known by their single version only, and nothing says so.
            Take::Unsure
        } else {
            Take::Another
        }
    }

    fn is_the_same(&self) -> bool {
        // "05" by nobody: a track's number stood in the artist's place, so there is only the title to go by.
        let title = text_key(self.text.title());
        let artist = self.text.artist();
        // Without the zero it may be a name ("311").
        if artist.starts_with('0') && is_number(artist) && self.song.titles.iter().any(|t| text_key(t) == title) {
            return true;
        }
        self.readings().any(|(title, who)| {
            self.same_title(title, who)
                && self.take(title) == Take::Same
                && (same_artist_with(self.text.artist(), &[who.to_owned()], self.names)
                    || self.is_called_after_the_album(title, who)
                    || self.is_named_in(title)
                    || self.is_the_same_in_another_script(title, who))
        })
    }

    /// One piece, and other players named on each side, with nothing that says it is one recording all the same.
    fn is_by_other_players(&self) -> bool {
        let known = self.near || self.on_it && album_tells(self.text.title(), self.text.release());
        !known && other_players(self.text.artist(), &people(&self.song.artist), self.names)
    }

    /// The name of the work our album is the music of; `None` when the song is called like it, as then it
    /// says no more than the title.
    fn work(&self) -> Option<String> {
        let work = roman_words(&work_key(self.text.release()?));
        let title = roman_words(&text_key(Title::parse(self.text.title()).core()));
        (!work.is_empty() && work != title).then_some(work)
    }

    /// Whether `who` is no person but the film or the game our album is the music of, as uploaders write it:
    /// "Star Quest OST" for the composer. A band may be called like an album ("Harbour", "Harbour Tapes"), so
    /// a short name needs more; and the title has to be the same to the last word.
    fn is_called_after_the_album(&self, title: &str, who: &str) -> bool {
        let Some(work) = self.work() else { return false };
        let words = work.split(' ').count();
        let called = if roman_words(&work_key(who)) == work {
            words > 1 || self.near
        } else {
            let who = format!(" {} ", roman_words(&text_key(who)));
            who.split_once(&format!(" {work} ")).is_some_and(|(_, rest)| words > 2 || self.near || says_music(rest))
        };
        called && same_words(Title::parse(title).plain(), Title::parse(self.text.title()).plain())
    }

    /// Whether the title says our artist or album beside the song ("Ana Ruiz: Tide", by a channel). Covers are
    /// called so too: the length, or the words for the take, have to agree.
    fn is_named_in(&self, title: &str) -> bool {
        let key = text_key(title);
        let artist = credit_parts(self.text.artist()).iter().any(|a| *a != key && contained(a, &key));
        let work = || {
            let work = self.work().filter(|w| w.contains(' '));
            work.is_some_and(|w| format!(" {} ", roman_words(&key)).contains(&format!(" {w} ")))
        };
        (self.near || share_a_word(&Title::parse(self.text.title()), &Title::parse(title))) && (artist || work())
    }

    /// "平野" and "Hirano" can't be compared: the title, the album and the length say it.
    fn is_the_same_in_another_script(&self, title: &str, who: &str) -> bool {
        let wanted = Wanted {
            title: self.text.title(),
            artist: self.text.artist(),
            album: self.text.release(),
            duration_ms: self.text.duration.map(|d| d.0),
            origin: SongOrigin::Release,
        };
        let artists = [who.to_owned()];
        self.song.releases.iter().any(|album| {
            let offer = Offer {
                title,
                artists: &artists,
                album: Some(album),
                duration_ms: self.song.length.map(|d| d.0),
                version: Title::parse(title).version(),
                kind: OfferKind::Song,
            };
            same_but_for_script(&wanted, &offer, &score_with(&wanted, &offer, self.names))
        })
    }

    fn is_another(&self) -> bool {
        let mut takes = self.readings().filter(|(title, who)| self.same_title(title, who)).map(|(t, _)| self.take(t));
        if let Some(first) = takes.next() {
            return first == Take::Another && takes.all(|t| t == Take::Another);
        }
        let title = self.text.title();
        let other_number = |t: &String| only_numbers_differ(title, t);
        let whole = |t: &String| only_numbers_differ(title, &format!("{} - {t}", self.song.artist));
        let titles = &self.song.titles;
        !self.near && !titles.is_empty() && (titles.iter().all(other_number) || titles.iter().all(whole))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AliasRelation, AliasSource, Aliases};
    use super::*;
    use crate::time::DurationMs;

    /// Artist, title, album ("" for none) and seconds (0 for unknown).
    type Said<'a> = (&'a str, &'a str, &'a str, u64);

    fn judged_with(ours: Said<'_>, theirs: Said<'_>, names: &Aliases) -> Heard {
        let secs = |s: u64| (s > 0).then_some(DurationMs(s * 1000));
        let mut text = ListenText::new(ours.0, ours.1, Some(ours.2).filter(|a| !a.is_empty())).unwrap();
        text.duration = secs(ours.3);
        let song = Candidate {
            titles: vec![theirs.1.into()],
            artist: theirs.0.into(),
            length: secs(theirs.3),
            releases: Some(theirs.2.to_owned()).into_iter().filter(|a| !a.is_empty()).collect(),
        };
        heard(&text, &song, names)
    }

    fn all(verdict: Heard, cases: &[(Said<'_>, Said<'_>)]) {
        for (ours, theirs) in cases {
            assert_eq!(judged_with(*ours, *theirs, &Aliases::default()), verdict, "{ours:?} / {theirs:?}");
        }
    }

    /// Hundreds of these were asked about, "another name, another artist and another album" (owner, 2026-12-24).
    #[test]
    fn the_same_names_written_otherwise_are_no_question() {
        all(
            Heard::Same,
            &[
                (
                    ("Ana Ruiz", "Tide", "Harbour", 200),
                    ("Ana Ruiz feat. Leo Paz", "Tide (feat. Leo Paz)", "Best Of", 201),
                ),
                (("Ana Ruiz", "Tide - 2011 Remaster", "Harbour", 200), ("Ana Ruiz", "Tide", "Best Of", 201)),
                // A guest's name is no word for a karaoke track.
                (
                    ("Kite feat. Leo Paz and Kara Moth", "Tide", "Harbour", 0),
                    ("Kite", "Tide (feat. Leo Paz & Kara Moth)", "Harbour", 209),
                ),
                (
                    ("Ivan Brahmsky", "Brahmsky: Suite No. 2", "Harbour", 200),
                    ("Ivan Brahmsky", "Suite No. 2", "Best Of", 201),
                ),
                (
                    ("Ivan Pavel Brahmsky", "Suite", "", 0),
                    ("A Pianist, Ivan Pavel Brahmsky", "I.P. Brahmsky: Suite", "", 0),
                ),
                (("Ana Ruiz", "Tide (Kite Remix)", "Harbour", 0), ("Ana Ruiz", "Tide - Kite Remix", "Best Of", 0)),
                (("Ana Ruiz", "Tide - 2011 Mix", "Harbour", 0), ("Ana Ruiz", "Tide - Remastered 2011", "Best Of", 0)),
                (("Ana Ruiz", "Tide - Mono", "Harbour", 0), ("Ana Ruiz", "Tide", "Harbour (Deluxe Edition)", 0)),
            ],
        );
    }

    /// One piece by the same composer, and other players named on each side.
    #[test]
    fn a_piece_by_other_players_is_a_question() {
        let ours = "Ivan Brahmsky, Lake Symphony Chorus and Orchestra, Lake Symphony Orchestra, Leo Paz";
        let theirs = "Ivan Brahmsky, Mill Symphony Orchestra and Choir, Kara Moth";
        // The album is only called like the piece.
        all(Heard::Unsure, &[((ours, "Harbour: I. Tide", "Harbour", 0), (theirs, "Harbour: I. Tide", "Harbour", 156))]);
        all(
            Heard::Same,
            &[
                ((ours, "Harbour: I. Tide", "Harbour", 156), (theirs, "Harbour: I. Tide", "Harbour", 156)),
                ((ours, "Tide", "Paz at the Lake", 0), (theirs, "Tide", "Paz at the Lake", 156)),
                ((ours, "Tide", "", 0), ("Ivan Brahmsky, Leo Paz", "Tide", "", 156)),
                (("Ivan Brahmsky", "Tide", "", 0), (theirs, "Tide", "", 156)),
                // 28 songs of a real history: one of two composers, spelled in two ways.
                (
                    ("Leo Paz; Ivan Brahmskyna", "Tide", "Star Quest", 0),
                    ("Leo Paz, Ivan Brahmsky", "Tide", "Quest", 156),
                ),
            ],
        );
    }

    /// Uploaders name the game where the composer belongs.
    #[test]
    fn a_channel_called_after_the_album_is_no_other_artist() {
        let ours = ("加藤花", "Night Harbour", "Star Quest IV", 0);
        all(
            Heard::Same,
            &[
                (ours, ("Star Quest 4", "Night Harbour", "Night Harbour", 90)),
                (ours, ("Star Quest IV OST", "Night Harbour", "Night Harbour", 90)),
                // The upload's name was read the wrong way round.
                (ours, ("Night Harbour", "Star Quest IV", "Star Quest IV", 90)),
            ],
        );
        all(
            Heard::Unsure,
            &[
                (ours, ("Star Quest IV", "Night Harbour (With Storm)", "", 90)),
                // Bands called like an album, or nearly.
                (("Ana Ruiz", "Tide", "Harbour", 200), ("Harbour Tapes", "Tide", "Best Of", 215)),
                (("Ana Ruiz", "Tide", "Harbour", 0), ("Harbour", "Tide", "Best Of", 215)),
                // The album is somebody's songbook, and this is the somebody.
                (("Leo Paz", "Tide", "The Ana Ruiz Songbook", 0), ("Ana Ruiz", "Tide", "Best Of", 215)),
            ],
        );
    }

    #[test]
    fn a_channels_upload_that_names_the_artist_needs_the_length() {
        let theirs = ("Harbour Radio", "Ana Ruiz: Lake Concert", "Ana Ruiz: Lake Concert", 1_201);
        all(Heard::Same, &[(("Ana Ruiz", "Lake Concert", "", 1_200), theirs)]);
        all(
            Heard::Unsure,
            &[
                (("Ana Ruiz", "Lake Concert", "", 0), theirs),
                (("Ana Ruiz", "Lake Concert", "", 1_190), theirs),
                (("Ana Ruiz", "Tide", "Harbour", 0), ("Tribute Band", "Tide (Ana Ruiz)", "", 200)),
            ],
        );
    }

    #[test]
    fn a_tracks_number_is_nobodys_name() {
        all(Heard::Same, &[(("05", "Paper Moon", "", 0), ("Ana Ruiz", "Paper Moon", "Harbour", 200))]);
        all(Heard::Unsure, &[(("311", "Paper Moon", "", 0), ("Ana Ruiz", "Paper Moon", "Harbour", 200))]);
    }

    #[test]
    fn another_take_is_not_what_was_heard() {
        all(
            Heard::Another,
            &[
                (("Ana Ruiz", "Tide", "Harbour", 200), ("Ana Ruiz", "Tide", "Harbour", 262)),
                (("Ana Ruiz", "Tide", "Harbour", 0), ("Ana Ruiz", "Tide", "Live in Lake Hall", 215)),
                (("Ana Ruiz", "Tide", "Harbour", 200), ("Ana Ruiz", "Tide (Slowed + Reverb)", "Best Of", 215)),
                (("Ana Ruiz", "Tide (Acoustic)", "", 0), ("Ana Ruiz", "Tide", "Harbour", 215)),
                (("Ana Ruiz", "Tide (Kite Remix)", "", 0), ("Ana Ruiz", "Tide (Moth Remix)", "", 215)),
                (("Ana Ruiz", "Tide - Live at Lake Hall", "", 0), ("Ana Ruiz", "Tide (Live in Porto, 2003)", "", 215)),
                (("Ana Ruiz", "4 PM - Snowy", "Star Quest", 0), ("Leo Paz", "1 PM (Snow)", "", 215)),
            ],
        );
    }

    /// Taken for the song itself in a real history (2026-12-26): a remix, a guitar's version, another take.
    #[test]
    fn a_title_that_says_how_it_sounds_is_not_the_plain_one() {
        let plain = ("Ana Ruiz", "Tide", "Harbour", 0);
        for theirs in [
            "Tide - Kite's hip-hop remix - kite #FREE DOWNLOAD in description",
            "Tide (guitar backing track)",
            "Tide (Alternate Version)",
            "Tide - Piano Solo",
            "Tide (Naked Version / Remastered 2013)",
            "Tide ft. Somebody【UTAUカバー】",
            "Tide - Extended Version",
        ] {
            all(
                Heard::Another,
                &[(plain, ("Ana Ruiz", theirs, "Best Of", 215)), (plain, ("Ana Ruiz", theirs, "Harbour", 215))],
            );
        }
        all(
            Heard::Another,
            &[
                (
                    ("Ana Ruiz", "Tide - Cello Version", "Harbour", 0),
                    ("Ana Ruiz", "Tide (Guitar Version)", "Harbour", 99),
                ),
                (
                    ("Ana Ruiz", "Tide - Sounds Of The 70s Session / 1971", "Harbour", 0),
                    ("Ana Ruiz", "Tide", "Harbour", 99),
                ),
                (("Ana Ruiz", "Tide - Directo Lake 2024", "", 243), ("Ana Ruiz", "Tide", "Harbour", 272)),
            ],
        );
        all(
            Heard::Same,
            &[(("Ana Ruiz", "Piano Tide", "Harbour", 200), ("Ana Ruiz", "Piano Tide - 2011 Remaster", "Best Of", 201))],
        );
    }

    /// An app that counts the page's length, or the whole album's (nine songs of one album, 2026-12-26).
    #[test]
    fn a_length_no_song_of_the_album_has_says_nothing() {
        all(
            Heard::Same,
            &[(("Ana Ruiz", "Tide", "Harbour", 2_061), ("Ana Ruiz", "Tide", "Harbour (Deluxe Edition)", 284))],
        );
        all(
            Heard::Another,
            &[
                (("Ana Ruiz", "Tide", "Best Of", 2_061), ("Ana Ruiz", "Tide", "Harbour", 284)),
                (("Ana Ruiz", "Tide", "Harbour", 200), ("Ana Ruiz", "Tide", "Harbour", 284)),
            ],
        );
    }

    #[test]
    fn what_the_names_leave_open_is_asked() {
        all(
            Heard::Unsure,
            &[
                (("Ana Ruiz", "Tide", "Harbour", 200), ("Ana Ruiz", "Ebb", "Best Of", 215)),
                // The song may be known by its single alone.
                (("Ana Ruiz", "Tide - Single Version", "Best Of", 0), ("Ana Ruiz", "Tide", "Harbour", 215)),
                // One says more than the other, and nothing against it.
                (("Ana Ruiz", "Tide (Live)", "", 0), ("Ana Ruiz", "Tide (Live in Porto, 2003)", "", 215)),
                // The names say one thing and the length another.
                (("Ana Ruiz", "Tide", "Harbour", 214), ("Ana Ruiz", "Tide (Moth Mashup)", "", 215)),
                // The same concert whose tags left "Live" out, or the studio album of that name.
                (("Ana Ruiz", "Tide", "Harbour (Live)", 0), ("Ana Ruiz", "Tide", "Harbour", 215)),
                // The number is on one side only.
                (("Ana Ruiz", "Tide 2", "Harbour", 0), ("Ana Ruiz", "Tide", "Best Of", 215)),
            ],
        );
    }

    /// A composer in two scripts: by a name known for them, or by the album and the length.
    #[test]
    fn an_artist_in_another_script_is_the_same_one() {
        let ours = ("加藤花", "Tide", "Harbour", 200);
        let none = Aliases::default();
        assert_eq!(judged_with(ours, ("Hana Kato", "Tide", "Harbour", 201), &none), Heard::Same);
        assert_eq!(judged_with(ours, ("Hana Kato", "Tide", "Best Of", 201), &none), Heard::Unsure);
        let mut names = Aliases::default();
        names.add("加藤花", "Hana Kato", AliasRelation::Same, AliasSource::Library);
        assert_eq!(judged_with(ours, ("Hana Kato", "Tide", "Best Of", 201), &names), Heard::Same);
    }

    /// Judges pairs of a real history: a line each of artist, title, album and seconds as heard, and the same of the
    /// song, after a name for it; tabs between. Prints each with the verdict.
    #[test]
    #[ignore = "needs a file of pairs (CHORUS_HEARD_PAIRS)"]
    fn real_pairs() {
        let file = std::fs::read_to_string(std::env::var("CHORUS_HEARD_PAIRS").unwrap()).unwrap();
        for line in file.lines() {
            let v: Vec<&str> = line.split('\t').collect();
            let secs = |at: usize| v[at].parse().unwrap_or(0);
            let judged = judged_with((v[1], v[2], v[3], secs(4)), (v[5], v[6], v[7], secs(8)), &Aliases::default());
            let mut text = ListenText::new(v[1], v[2], Some(v[3]).filter(|a| !a.is_empty())).unwrap();
            text.duration = (secs(4) > 0).then_some(DurationMs(secs(4) * 1000));
            let song = Candidate {
                titles: vec![v[6].into()],
                artist: v[5].into(),
                length: (secs(8) > 0).then_some(DurationMs(secs(8) * 1000)),
                releases: vec![v[7].into()],
            };
            let score = matching::score(&text, &song);
            let sure = score.clear || (score.value >= 0.9 && score.accepted());
            println!("PAIR\t{judged:?}{}\t{line}", if sure { "+sure" } else { "" });
        }
    }
}
