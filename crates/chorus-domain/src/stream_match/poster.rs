//! Who put a row there, and whether it says that it is something else than the song (owner, 2026-12-26: a stranger's
//! mashup played as Mano Negra's own song).
//!
//! The order of streams (DISCOVERY.md Q3) comes from here: a service's own page of the song, then the artist's own
//! channel, then anybody's upload, which is only ever a guess.

use std::collections::BTreeSet;

use super::aliases::NameEvidence;
use super::titles::credit_parts;
use super::{ArtistBasis, MatchProfile, Offer, OfferKind, StreamScore, VersionAgreement, Wanted, text_key};
use crate::stream::{ProviderId, TrackKind};
use crate::title::RecordingVersion;
use crate::upload::of_topic;
use crate::words::{Text, Thing, is_official_word};

crate::wire_enum! {
    /// Who put a stream there (`copy.poster`). The order is that of trust.
    #[derive(PartialOrd, Ord)]
    pub enum Poster {
        /// The label or the artist sells or releases it there: a song of YouTube Music, a page of Bandcamp.
        Service = "service",
        /// The artist's own channel or account.
        Artist = "artist",
        /// Somebody else, or nobody knows.
        Other = "other",
    }
}

/// How far a row can be trusted by where it stands. `proven`: the service vouches for the account.
pub const fn kind_of(at: ProviderId, kind: TrackKind, proven: bool) -> OfferKind {
    match (kind, at) {
        (TrackKind::Song, _) => OfferKind::Song,
        (_, ProviderId::Bandcamp) => OfferKind::Page,
        // Anybody may take a band's name at SoundCloud, and write it beside any song.
        (_, ProviderId::SoundCloud) if !proven => OfferKind::Upload,
        (_, ProviderId::SoundCloud | ProviderId::YouTube | ProviderId::YtMusic) => OfferKind::Video,
    }
}

/// Words in a channel's name that don't make it another's: "Kite Official", "KiteVEVO".
const BESIDE_A_NAME: [&str; 7] = ["channel", "youtube", "vevo", "canal", "kanal", "chaine", "tv"];

/// `text` without spaces: a channel is written "NightForestVEVO".
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect()
}

/// Whether `channel` is called as the artist and nothing else. "Kite Covers" and "Kite Tribute Band" aren't Kite's.
fn is_channel_of(channel: &str, artist: &str, names: &dyn NameEvidence) -> bool {
    let called = |name: &str| {
        let key = text_key(name);
        let kept: Vec<&str> =
            key.split_whitespace().filter(|w| !BESIDE_A_NAME.contains(w) && !is_official_word(w)).collect();
        let whole = kept.concat();
        whole.strip_suffix("vevo").unwrap_or(&whole).to_owned()
    };
    let theirs: BTreeSet<String> = std::iter::once(channel)
        .chain(channel.split(['/', '|']))
        .map(|part| called(of_topic(part).unwrap_or(part)))
        .filter(|n| !n.is_empty())
        .collect();
    credit_parts(artist).iter().any(|part| {
        let related = names.related(part).into_iter().map(|(name, _)| name);
        std::iter::once(part.clone()).chain(related).any(|name| theirs.contains(&squeezed(&name)))
    })
}

/// Who put a row of `kind` there, called `by`, for a song of `artist`.
pub fn poster_of(kind: OfferKind, by: &[String], artist: &str, names: &dyn NameEvidence) -> Poster {
    match kind {
        OfferKind::Song | OfferKind::Page => Poster::Service,
        OfferKind::Video if by.iter().any(|channel| is_channel_of(channel, artist, names)) => Poster::Artist,
        OfferKind::Video | OfferKind::Upload => Poster::Other,
    }
}

/// What the row's text says it is that the wanted song isn't: a cover, a mashup, a lesson. `None`: nothing.
///
/// A song's own page is written by the label, which marks a version in ways of its own: only what no artist's own song
/// is counts there.
pub fn says_it_is_other(w: &Wanted<'_>, title: &str, by: &[String], kind: OfferKind) -> Option<Thing> {
    let wanted = [w.title, w.artist, w.album.unwrap_or_default()].join(" | ");
    let mut known = Text::of(&wanted).things();
    if super::wanted_version(w.title, w.album) == RecordingVersion::Live {
        known.insert(Thing::Live);
    }
    let strange = |t: &Thing| kind != OfferKind::Song || t.is_never_the_artists();
    let by_whom = Text::of(&by.join(" | ")).things();
    let said = Text::of(title).things().into_iter().filter(strange);
    said.chain(by_whom.into_iter().filter(|t| t.is_never_the_artists())).find(|t| !known.contains(t))
}

/// Whether a row nobody is sure of may play for the song until a person says, shown as a guess. An upload of somebody
/// else's must name the song and the artist and be as long; what says it is something else never may, nor a whole symphony
/// for one of its movements.
pub fn may_be_guessed(o: &Offer<'_>, s: &StreamScore) -> bool {
    if super::is_concert(s) {
        return false;
    }
    match o.kind {
        OfferKind::Song => s.other.is_none(),
        OfferKind::Page | OfferKind::Video | OfferKind::Upload => {
            let named = s.basis != ArtistBasis::Unmatched && s.length_ok(MatchProfile::Own) == Some(true);
            s.other.is_none() && s.version != VersionAgreement::Conflicting && (s.poster != Poster::Other || named)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Aliases, SongOrigin};
    use super::*;

    fn poster(channel: &str, artist: &str) -> Poster {
        poster_of(OfferKind::Video, &[channel.to_owned()], artist, &Aliases::default())
    }

    #[test]
    fn a_channel_is_the_artists_when_it_is_called_so_and_nothing_else() {
        for channel in [
            "Night Forest",
            "NightForestVEVO",
            "Night Forest - Topic",
            "Night Forest Official",
            "Night Forest / 夜の森",
        ] {
            assert_eq!(poster(channel, "Night Forest"), Poster::Artist, "{channel}");
        }
        for channel in
            ["Night Forest Covers", "Night Forest Tribute Band", "Night Forest Fans", "Somebody", "Official", ""]
        {
            assert_eq!(poster(channel, "Night Forest"), Poster::Other, "{channel}");
        }
        assert_eq!(poster("Night Forest", "Kite feat. Night Forest"), Poster::Artist);
        let by = ["Night Forest".to_owned()];
        assert_eq!(poster_of(OfferKind::Upload, &by, "Night Forest", &Aliases::default()), Poster::Other);
    }

    #[test]
    fn where_a_row_stands_says_how_far_it_is_trusted() {
        assert_eq!(kind_of(ProviderId::YtMusic, TrackKind::Song, false), OfferKind::Song);
        assert_eq!(kind_of(ProviderId::YtMusic, TrackKind::Video, false), OfferKind::Video);
        assert_eq!(kind_of(ProviderId::Bandcamp, TrackKind::Upload, false), OfferKind::Page);
        assert_eq!(kind_of(ProviderId::SoundCloud, TrackKind::Upload, false), OfferKind::Upload);
        assert_eq!(kind_of(ProviderId::SoundCloud, TrackKind::Upload, true), OfferKind::Video);
    }

    #[test]
    fn a_text_says_what_the_song_isnt() {
        let says = |title: &str, artist: &str, text: &str, by: &str| {
            let w = Wanted { title, artist, album: None, duration_ms: None, origin: SongOrigin::Release };
            says_it_is_other(&w, text, &[by.to_owned()], OfferKind::Upload)
        };
        let of = |text: &str| says("Night Forest", "Kite", text, "Somebody");
        for (text, thing) in [
            ("Kite - Night Forest (cover)", Thing::Cover),
            ("Night Forest - Kite, covered by Moth", Thing::Cover),
            ("Kite - Night Forest LIVE 1994", Thing::Live),
            ("Kite - Night Forest (Moth Remix)", Thing::Remix),
            ("Kite - Night Forest [slowed + reverb]", Thing::Remix),
            ("Kite - Night Forest sped up", Thing::Remix),
            ("Kite - Night Forest Nightcore", Thing::Remix),
            ("Kite Vs Moth - Night Forest", Thing::Mashup),
            ("Kite & Moth mash-up Night Forest", Thing::Mashup),
            ("Kite - Night Forest karaoke", Thing::Karaoke),
            ("Night Forest (Kite tribute)", Thing::Tribute),
            ("Kite - Night Forest instrumental", Thing::Instrumental),
            ("Kite - Night Forest (8-bit)", Thing::Arranged),
            ("Kite - Night Forest guitar lesson", Thing::Lesson),
            ("How to play Night Forest by Kite", Thing::Lesson),
            ("Kite - Night Forest acoustic", Thing::Acoustic),
        ] {
            assert_eq!(of(text), Some(thing), "{text}");
        }
        for text in [
            "Kite - Night Forest",
            "Kite - Night Forest (Official Video)",
            "Kite - Night Forest (Original Mix)",
            "Kite - Night Forest (2011 Remaster) [Lyrics] HD",
        ] {
            assert_eq!(of(text), None, "{text}");
        }
        assert_eq!(says("Live and Let Die", "Kite", "Kite - Live and Let Die", "x"), None);
        assert_eq!(says("Cover Me", "Kite", "Kite - Cover Me", "x"), None, "its name");
        assert_eq!(says("Night Forest", "Kite vs Moth", "Kite vs. Moth - Night Forest", "x"), None, "its artist");
        assert_eq!(says("Night Forest (Live)", "Kite", "Kite - Night Forest en vivo", "x"), None, "as asked");
        assert_eq!(says("Night Forest", "Kite", "Night Forest", "Kite Karaoke"), Some(Thing::Karaoke), "its channel");
    }

    /// A tribute band's record is a song's page too, and its artist holds the artist's name.
    #[test]
    fn a_labels_page_is_other_only_when_no_artists_own_song_is_so() {
        let w = Wanted {
            title: "Night Forest",
            artist: "Kite",
            album: None,
            duration_ms: None,
            origin: SongOrigin::Release,
        };
        let says = |title: &str, by: &str| says_it_is_other(&w, title, &[by.to_owned()], OfferKind::Song);
        assert_eq!(says("Night Forest", "The Kite Tribute Band"), Some(Thing::Tribute));
        assert_eq!(says("Night Forest (Originally Performed by Kite)", "Moth"), Some(Thing::Tribute));
        assert_eq!(says("Night Forest (2011 Mix)", "Kite"), None);
    }
}
