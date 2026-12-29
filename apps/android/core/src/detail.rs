//! Everything about one song: its facts, who made it, the albums it is on, its copies (and which one plays), and
//! the other versions the stream providers have.

use std::collections::HashSet;
use std::sync::Arc;

use chorus_client_core::details::{self, Appearance, CopyDetail, Fact, SongPage, any_song_page};
use chorus_domain::catalog::CreditRole;
use chorus_domain::id::{ArtistUid, RecordingUid};
use chorus_domain::stream_match::Kin;
use chorus_wire::catalog::OtherVersion;

use crate::app::{Chorus, recording_of};
use crate::beyond::{Listed, To, offered};
use crate::live::Live;
use crate::shelf::{Shelf, capital};
use crate::views::{Album, Place, Song, Trouble, unanswered};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Told {
    pub label: String,
    pub value: String,
    /// The page a tap opens in the browser.
    pub link: Option<String>,
}

/// Who did what on a song: "Composer", "Someone · from MusicBrainz".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Did {
    pub told: Told,
    /// Their page, or for a composer who isn't an artist here the songs they wrote.
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SongCopy {
    pub id: String,
    /// "FLAC · 16-bit · 44.1 kHz".
    pub name: String,
    pub facts: Vec<Told>,
    /// The person chose it.
    pub chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Appears {
    pub to: To,
    /// "Days · track 1".
    pub name: String,
    /// "Someone · 1971"; empty when the album isn't in this phone's copy.
    pub under: String,
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Details {
    pub title: String,
    pub artist: String,
    pub facts: Vec<Told>,
    pub credits: Vec<Did>,
    pub copies: Vec<SongCopy>,
    pub albums: Vec<Appears>,
    /// "Live version of", before the name of `song`.
    pub version_of: String,
    /// The song this is a version of.
    pub song: Option<Song>,
    /// Its other versions here.
    pub versions: Vec<Song>,
    /// What it was made from and what was made from it: remixes, edits, samples.
    pub related: Vec<Made>,
}

/// Songs a song was made from, or that were made from it, by what they are to it: "Samples", "Remixes".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Made {
    pub title: String,
    pub songs: Vec<Song>,
}

/// A song at the stream providers.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Elsewhere {
    /// The same recording.
    pub same: Vec<Listed>,
    /// The song by its artist, sung or mixed another time.
    pub versions: Vec<Listed>,
    pub covers: Vec<Listed>,
    /// Why there may be more: a service gave no answer. Empty: all did.
    pub silent: String,
}

#[uniffi::export]
impl Chorus {
    /// From this phone's copy of the library, so without the server too; a song it doesn't hold is asked of the server.
    pub async fn details(self: Arc<Self>, song: String) -> Result<Details, Trouble> {
        let (live, id) = self.recorded(&song).await?;
        self.on_core(async move {
            any_song_page(&live.session.client, id).await.map(|p| of(&live.shelf(), p)).map_err(Trouble::of)
        })
        .await
    }

    /// What another app is told of a song: its name, who it is by, and where anybody can hear it, when it streams.
    pub async fn told(self: Arc<Self>, song: String) -> Result<String, Trouble> {
        let (live, id) = self.recorded(&song).await?;
        self.on_core(
            async move { any_song_page(&live.session.client, id).await.map(|p| told_of(&p)).map_err(Trouble::of) },
        )
        .await
    }

    /// Play this copy of a song from now on; `None`: the best one, as chorus sees it.
    pub async fn choose_copy(self: Arc<Self>, song: String, copy: Option<String>) -> Result<Details, Trouble> {
        let (live, id) = self.recorded(&song).await?;
        let copy = copy.map(|c| c.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move {
            details::pin_copy(&live.session.client, id, None, copy)
                .await
                .map(|p| of(&live.shelf(), p))
                .map_err(Trouble::of)
        })
        .await
    }

    /// A song at the stream providers: itself, its other versions and its covers.
    pub async fn versions(self: Arc<Self>, song: String) -> Result<Elsewhere, Trouble> {
        let (live, id) = self.recorded(&song).await?;
        self.on_core(async move {
            let list = live.session.client.api().recording_versions(id).await.map_err(Trouble::of)?;
            let of = |kin: Kin| {
                let some = list.versions.iter().filter(|v| v.kin == kin);
                some.filter_map(|v| offered(&v.hit)).collect()
            };
            let (same, versions, covers) = (of(Kin::Same), of(Kin::Version), of(Kin::Cover));
            let silent = if list.silent.is_empty() { String::new() } else { unanswered(list.why) };
            Ok(Elsewhere { same, versions, covers, silent })
        })
        .await
    }
}

impl Chorus {
    pub(crate) async fn recorded(&self, song: &str) -> Result<(Live, RecordingUid), Trouble> {
        let live = self.signed_in()?;
        let track = song.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let id = recording_of(&live, track).await?;
            Ok((live, id))
        })
        .await
    }
}

fn told_of(p: &SongPage) -> String {
    let words = format!("{} – {}", p.title, p.credit);
    p.link.as_ref().map_or_else(|| words.clone(), |at| format!("{words}\n{at}"))
}

/// What each copy is called: several are told apart by the album each is from.
fn copy_names(p: &SongPage) -> Vec<String> {
    let name = |c: &CopyDetail| {
        let on = p.appearances.iter().find(|a| Some(a.edition) == c.edition);
        on.filter(|_| p.copies.len() > 1).map_or_else(|| c.label.clone(), |a| format!("{} · {}", c.label, a.label))
    };
    p.copies.iter().map(name).collect()
}

fn of(shelf: &Shelf, p: SongPage) -> Details {
    let here = |v: &OtherVersion| shelf.song(v.track?);
    let version = p.version.as_deref().unwrap_or("another");
    let one = |f: Fact| Told { label: capital(&f.label), value: f.value, link: f.link };
    let told = |facts: Vec<Fact>| -> Vec<Told> { facts.into_iter().map(one).collect() };
    let credited = |(f, (who, role)): (Fact, (ArtistUid, CreditRole))| Did {
        told: one(f),
        place: their_place(who.to_string(), role, shelf.library.artist(who).is_some_and(|a| !a.albums.is_empty())),
    };
    let names = copy_names(&p);
    Details {
        version_of: format!("{} version of", capital(version)),
        song: p.versions.iter().find(|v| v.is_song).and_then(here),
        versions: p.versions.iter().filter(|v| !v.is_song).filter_map(here).collect(),
        related: p
            .related
            .iter()
            .map(|(title, songs)| Made { title: (*title).into(), songs: songs.iter().filter_map(here).collect() })
            .filter(|m| !m.songs.is_empty())
            .collect(),
        title: p.title,
        artist: p.credit,
        facts: told(p.facts),
        credits: p.credits.into_iter().zip(p.people).map(credited).collect(),
        copies: p
            .copies
            .into_iter()
            .zip(names)
            .map(|(c, name)| SongCopy { id: c.id.to_string(), name, facts: told(c.facts), chosen: c.pinned })
            .collect(),
        albums: once(p.appearances)
            .into_iter()
            .map(|a| appears(a.label, a.edition.to_string(), shelf.album(a.group)))
            .collect(),
    }
}

/// Each album once: editions of one name, with the song in the same place, look the same.
fn once(mut all: Vec<Appearance>) -> Vec<Appearance> {
    let mut seen = HashSet::new();
    all.retain(|a| seen.insert((a.group, a.label.clone())));
    all
}

fn their_place(id: String, role: CreditRole, artist_here: bool) -> Option<Place> {
    if artist_here {
        return Some(Place::Artist { id });
    }
    (role == CreditRole::Composer).then_some(Place::Composer { id })
}

/// `edition`: for the server's page of an album that isn't here.
fn appears(name: String, edition: String, album: Option<Album>) -> Appears {
    let Some(a) = album else {
        let to = To::Album { at: format!("chorus:{edition}") };
        return Appears { to, name, under: String::new(), cover: Some(edition) };
    };
    let under = a.year.map_or_else(|| a.artist.clone(), |y| format!("{} · {y}", a.artist));
    Appears { to: To::Here { place: Place::Album { id: a.id } }, name, under, cover: a.cover }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn a_credit_leads_to_who_has_a_page() {
        let to = |role, here| their_place("7".into(), role, here);
        assert_eq!(to(CreditRole::Producer, true), Some(Place::Artist { id: "7".into() }));
        assert_eq!(to(CreditRole::Composer, true), Some(Place::Artist { id: "7".into() }));
        assert_eq!(to(CreditRole::Composer, false), Some(Place::Composer { id: "7".into() }));
        assert_eq!(to(CreditRole::Producer, false), None);
    }

    #[test]
    fn an_album_not_here_yet_is_still_listed() {
        let mut album = Album {
            id: "7".into(),
            title: "Days".into(),
            artist: "Someone".into(),
            year: Some(1971),
            cover: Some("c".into()),
            songs: 1,
            files: 1,
            here: 0,
            loved: false,
            letter: String::new(),
        };
        let on = |a: Option<Album>| appears("Days · track 1".into(), "7".into(), a);
        assert_eq!((on(Some(album.clone())).under.as_str(), on(None).under.as_str()), ("Someone · 1971", ""));
        assert_eq!(on(Some(album.clone())).cover.as_deref(), Some("c"));
        album.year = None;
        assert_eq!(on(Some(album)).under, "Someone");
        assert_eq!(on(None).name, "Days · track 1");
        assert_eq!(on(None).to, To::Album { at: "chorus:7".into() }, "the server has its page");
    }

    #[test]
    fn two_editions_of_an_album_are_one_line_unless_they_differ() {
        let on = |group: u128, edition: u128, label: &str| Appearance {
            group: Uid::from_u128(group),
            edition: Uid::from_u128(edition),
            label: label.into(),
        };
        let all = vec![
            on(1, 1, "X · track 11"),
            on(1, 2, "X · track 11"),
            on(1, 3, "X (Deluxe) · track 11"),
            on(1, 4, "X · track 12"),
            on(2, 5, "X · track 11"),
        ];
        let left: Vec<_> = once(all).into_iter().map(|a| a.edition).collect();
        assert_eq!(left, [1, 3, 4, 5].map(Uid::from_u128));
    }

    #[test]
    fn copies_are_told_apart_by_their_album_and_a_shared_song_has_its_link() {
        let copy = |n: u128, edition: Option<u128>| CopyDetail {
            id: Uid::from_u128(n),
            track: None,
            pinned: false,
            edition: edition.map(Uid::from_u128),
            pinned_on_edition: false,
            label: "FLAC".into(),
            facts: Vec::new(),
        };
        let on = |n: u128, label: &str| Appearance {
            group: Uid::from_u128(n),
            edition: Uid::from_u128(n),
            label: label.into(),
        };
        let mut page = SongPage {
            id: Uid::from_u128(1),
            title: "Morning".into(),
            credit: "Someone".into(),
            facts: Vec::new(),
            credits: Vec::new(),
            people: Vec::new(),
            copies: vec![copy(1, Some(1)), copy(2, Some(2)), copy(3, None)],
            link: None,
            appearances: vec![on(1, "Days · track 1"), on(2, "Best of · track 9")],
            version: None,
            versions: Vec::new(),
            related: Vec::new(),
        };
        assert_eq!(copy_names(&page), ["FLAC · Days · track 1", "FLAC · Best of · track 9", "FLAC"]);
        page.copies.truncate(1);
        assert_eq!(copy_names(&page), ["FLAC"], "alone it needs no album");
        assert_eq!(told_of(&page), "Morning – Someone", "a file has no address for others");
        page.link = Some("https://a.bandcamp.com/track/b".into());
        assert_eq!(told_of(&page), "Morning – Someone\nhttps://a.bandcamp.com/track/b");
    }
}
