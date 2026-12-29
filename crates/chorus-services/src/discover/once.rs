//! Each thing once in a search's answer, whoever has it [G-169] (DISCOVERY.md §9): the rows of the
//! same song, album or artist at several services make one, with the others behind it.
//!
//! * **The same song:** title without its version words and the upload's ("Official Video"), first artist and version alike, and the
//!   lengths within what a stream may differ. Two rows of one service stay apart when they differ in
//!   what a person can tell (a live take has another version, an edit another length).
//! * **The order:** what the words name comes first, then what has every word, then the rest; in each,
//!   the services' own order. A song's page of a service beats a video of it, and that an upload at SoundCloud.

use chorus_domain::key::{KeyKind, NameKey, sort_key};
use chorus_domain::stream::{RemoteRef, StreamRef, TrackKind};
use chorus_domain::title::{RecordingVersion, Title, album_key};
use chorus_domain::upload::without_noise;
use chorus_providers::stream::RemoteHit;

/// How far the lengths of one song may be apart: this, or [`SHARE`] of it (the stream matcher's own).
const APART_MS: u64 = 6_000;
/// A fortieth: 2.5 %.
const SHARE: u64 = 40;

/// A row, and the same thing at other services.
#[derive(Debug, Clone, PartialEq)]
pub struct Once {
    pub hit: RemoteHit,
    pub also: Vec<RemoteHit>,
}

#[derive(PartialEq, Eq)]
enum Name {
    Song(NameKey, NameKey, RecordingVersion),
    Album(String, NameKey),
    Artist(NameKey),
}

fn name_of(h: &RemoteHit) -> Name {
    let artist = NameKey::artist(h.artists.first().map_or("", String::as_str));
    match &h.target {
        RemoteRef::Track { .. } => Name::Song(Title::parse(&without_noise(&h.title)).core_key(), artist, h.version),
        RemoteRef::Album(_) => Name::Album(album_key(&h.title), artist),
        RemoteRef::Artist(_) => Name::Artist(NameKey::artist(&h.title)),
    }
}

/// A row that doesn't say its length is taken by its name.
fn as_long(a: Option<u64>, b: Option<u64>) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return true };
    a.abs_diff(b) <= APART_MS.max(a.max(b) / SHARE)
}

/// Whether a found song is one of the library's: each a title, who it is by and its length. The library's credit may
/// name more artists than the first one the service names.
pub(super) fn same_song(found: (&str, &str, Option<u64>), here: (&str, &str, Option<u64>)) -> bool {
    let (title, own) = (Title::parse(&without_noise(found.0)), Title::parse(here.0));
    title.version() == own.version()
        && title.core_key() == own.core_key()
        && as_long(found.2, here.2)
        && credited(found.1, here.1)
}

/// Whether the library's credit names this artist.
fn credited(by: &str, credit: &str) -> bool {
    let (by, credit) = (sort_key(by, KeyKind::Artist), sort_key(credit, KeyKind::Text));
    !by.is_empty() && format!(" {credit} ").contains(&format!(" {by} "))
}

/// Whether a found album is one of the library's: each a title and who it is by.
pub(super) fn same_album(found: (&str, &str), here: (&str, &str)) -> bool {
    album_key(found.0) == album_key(here.0) && credited(found.1, here.1)
}

pub(super) fn same_artist(found: &str, here: &str) -> bool {
    NameKey::artist(found) == NameKey::artist(here)
}

/// Which page of a song is best: the song's own, a shop's, a video, and last what anybody uploaded to SoundCloud.
const fn rank(h: &RemoteHit) -> u8 {
    match &h.target {
        RemoteRef::Track { kind: TrackKind::Upload, stream: StreamRef::Bandcamp(_) } => 1,
        RemoteRef::Track { kind: TrackKind::Video, .. } => 2,
        RemoteRef::Track { kind: TrackKind::Upload, .. } => 3,
        RemoteRef::Track { kind: TrackKind::Song, .. } | RemoteRef::Album(_) | RemoteRef::Artist(_) => 0,
    }
}

/// Words as they are compared: people type without accents.
fn plain(s: &str) -> String {
    sort_key(s, KeyKind::Text)
}

/// How well the words name it: 0 its name (with the artist or alone), 1 every word is in it, 2 not.
fn named(asked: &str, h: &RemoteHit) -> u8 {
    let (title, artist) = (plain(&h.title), plain(&h.artists.join(" ")));
    let core = plain(Title::parse(&without_noise(&h.title)).core());
    let whole = [title.clone(), core, format!("{title} {artist}"), format!("{artist} {title}")];
    if whole.iter().any(|w| w == asked) {
        return 0;
    }
    let all = format!("{title} {artist} {}", plain(h.album.as_deref().unwrap_or_default()));
    let there = |word: &str| all.split(' ').any(|w| w.starts_with(word));
    if asked.split(' ').all(there) { 1 } else { 2 }
}

/// The rows of `hits`, each thing once, in the order they answer `words`.
pub fn once(words: &str, hits: Vec<RemoteHit>) -> Vec<Once> {
    let mut found: Vec<(Name, Once)> = Vec::with_capacity(hits.len());
    for hit in hits {
        let name = name_of(&hit);
        let same = found.iter_mut().find(|(n, o)| *n == name && as_long(o.hit.duration_ms, hit.duration_ms));
        match same {
            Some((_, o)) if rank(&hit) < rank(&o.hit) => o.also.insert(0, std::mem::replace(&mut o.hit, hit)),
            Some((_, o)) => o.also.push(hit),
            None => found.push((name, Once { hit, also: Vec::new() })),
        }
    }
    let asked = plain(words);
    let mut rows: Vec<Once> = found.into_iter().map(|(_, o)| o).collect();
    rows.sort_by_cached_key(|o| named(&asked, &o.hit));
    rows
}

#[cfg(test)]
mod tests {
    use chorus_domain::stream::{ProviderId, VideoId};

    use super::*;

    fn song(id: &str, provider: ProviderId, title: &str, artist: &str, seconds: Option<u64>) -> RemoteHit {
        let v = VideoId::parse(id).unwrap();
        let (stream, kind) = match provider {
            ProviderId::YouTube => (StreamRef::YouTube(v), TrackKind::Video),
            _ => (StreamRef::YtMusic(v), TrackKind::Song),
        };
        RemoteHit {
            target: RemoteRef::Track { stream, kind },
            title: title.into(),
            version: Title::parse(title).version(),
            artists: vec![artist.into()],
            album: None,
            duration_ms: seconds.map(|s| s * 1000),
            year: None,
            thumbnail: None,
            explicit: false,
            isrc: None,
            album_type: None,
            plays: None,
            pages: Vec::new(),
            album_page: None,
        }
    }

    #[test]
    fn a_song_two_services_have_is_one_row_and_its_own_page_leads() {
        let (yt, music) = (ProviderId::YouTube, ProviderId::YtMusic);
        let rows = once(
            "radiohead karma police",
            vec![
                song("aaaaaaaaaaa", yt, "Karma Police (Official Video)", "Radiohead", Some(266)),
                song("bbbbbbbbbbb", music, "Karma Police", "Radiohead", Some(264)),
                song("ccccccccccc", music, "Karma Police (Live)", "Radiohead", Some(264)),
                song("ddddddddddd", music, "Karma Police", "Radiohead", Some(400)),
                song("eeeeeeeeeee", music, "Karma Police", "Somebody Else", Some(264)),
            ],
        );
        let said: Vec<_> = rows.iter().map(|o| (o.hit.target.key(), o.also.len())).collect();
        assert_eq!(said[0], ("bbbbbbbbbbb".to_owned(), 1), "{said:?}");
        assert_eq!(rows.len(), 4, "a concert, another cut and a cover are other songs");
        assert_eq!(rows[0].also[0].provider(), yt);
    }

    #[test]
    fn soundcloud_leads_only_what_nobody_else_has() {
        let video = song("aaaaaaaaaaa", ProviderId::YouTube, "Karma Police", "Radiohead", Some(264));
        let at = |stream: &str| RemoteHit {
            target: RemoteRef::Track { stream: stream.parse().unwrap(), kind: TrackKind::Upload },
            ..video.clone()
        };
        let rows = once(
            "karma police",
            vec![at("soundcloud:12"), video.clone(), at("bandcamp:https://radiohead.bandcamp.com/track/karma")],
        );
        let all: Vec<_> = rows[0].also.iter().map(|h| h.target.provider()).collect();
        assert_eq!((rows.len(), rows[0].hit.target.provider()), (1, ProviderId::Bandcamp));
        assert!(all.contains(&ProviderId::SoundCloud) && all.contains(&ProviderId::YouTube));
    }

    #[test]
    fn a_found_song_is_the_librarys_by_title_artist_version_and_length() {
        let here = ("Karma Police (Remastered)", "Radiohead & Someone", Some(264_000));
        assert!(same_song(("Karma Police (Official Video)", "Radiohead", Some(266_000)), here));
        assert!(same_song(("Karma Police", "The Radiohead", None), here), "no length said");
        assert!(!same_song(("Karma Police (Live)", "Radiohead", Some(264_000)), here));
        assert!(!same_song(("Karma Police", "Radio", Some(264_000)), here), "whole words");
        assert!(!same_song(("Karma Police", "", Some(264_000)), here));
        assert!(!same_song(("Karma Police", "Radiohead", Some(400_000)), here));
    }

    #[test]
    fn what_the_words_name_comes_first_and_the_rest_keeps_its_order() {
        let music = ProviderId::YtMusic;
        let rows = once(
            "creep",
            vec![
                song("aaaaaaaaaaa", music, "Nothing alike", "A", None),
                song("bbbbbbbbbbb", music, "Creeping Death", "Metallica", None),
                song("ccccccccccc", music, "Creep", "Radiohead", None),
                song("ddddddddddd", music, "Creep", "TLC", None),
            ],
        );
        let titles: Vec<_> = rows.iter().map(|o| o.hit.artists[0].as_str()).collect();
        assert_eq!(titles, ["Radiohead", "TLC", "Metallica", "A"]);
    }
}
