//! An artist's albums as one list, by kind: the library's own, known without the server too, and those that are
//! elsewhere (the web's `discography.ts` says the same).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chorus_client_core::sorting::Keys;
use chorus_domain::catalog::ArtistRelationKind;
use chorus_domain::id::ArtistUid;
use chorus_wire::catalog::RelationDto;
use chorus_wire::info::InfoDto;
use chorus_wire::whole::{AlbumCardDto, CreditedArtistDto};

use crate::app::Chorus;
use crate::beyond::{Card, Credited, To, credited, far_or_here, here};
use crate::browse::{Browsed, Sorting};
use crate::shelf::Shelf;
use crate::views::{Album, Place, Trouble, unanswered};

const KINDS: [&str; 3] = ["Albums", "Singles and EPs", "Live, compilations and more"];

/// What the server says of all albums of an artist, for [`Chorus::discography`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AllAlbums {
    pub albums: Vec<KnownAlbum>,
    /// `false`: somebody is still being asked, or gave no answer.
    pub complete: bool,
    /// Why no album from elsewhere is told; empty when some are, or there are none.
    pub silent: String,
}

/// An album of an artist, here or not.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KnownAlbum {
    pub card: Card,
    /// For [`Chorus::own_far`].
    pub at: String,
    /// Its place among the kinds: 0 is an album, 1 a single or an EP, 2 the rest.
    pub kind: u32,
    /// The server has files of it.
    pub held: bool,
    pub year: Option<i32>,
    pub songs: Option<u32>,
}

/// One kind of an artist's albums.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AlbumKind {
    pub title: String,
    pub albums: Vec<OneAlbum>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum OneAlbum {
    Ours { album: Album },
    Elsewhere { card: Card },
}

/// Who an artist belongs with, by what they are to them: "Members", "Formerly".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Tie {
    pub what: String,
    pub who: Vec<Credited>,
}

#[uniffi::export]
impl Chorus {
    /// The albums of an artist of the library, those that aren't here too.
    pub async fn elsewhere(self: Arc<Self>, artist: String) -> Result<AllAlbums, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let whole = live.session.client.api().full_artist(&format!("chorus:{artist}")).await;
            let whole = whole.map_err(Trouble::of)?;
            Ok(all(&live.shelf(), whole.albums, whole.complete, whole.why))
        })
        .await
    }

    /// The albums of an artist, the largest kind of work first; a kind without one is left out. `artist`: of the
    /// library, whose own albums stand among the `known`. `only_ours`: nothing from elsewhere, where there is some here.
    pub fn discography(
        &self,
        artist: Option<String>,
        known: Vec<KnownAlbum>,
        how: Sorting,
        only_ours: bool,
    ) -> Vec<AlbumKind> {
        let Some(live) = self.live() else { return Vec::new() };
        live.shelf().discography(artist.and_then(|a| a.parse().ok()), &known, &how, only_ours)
    }
}

/// The albums of a page of the server's.
pub fn all(shelf: &Shelf, albums: Vec<AlbumCardDto>, complete: bool, why: Option<String>) -> AllAlbums {
    let albums: Vec<_> = albums.into_iter().map(|a| known(shelf, a)).collect();
    let silent = why.filter(|_| albums.iter().all(|a| a.held)).map(|why| unanswered(Some(why)));
    AllAlbums { albums, complete, silent: silent.unwrap_or_default() }
}

fn known(shelf: &Shelf, a: AlbumCardDto) -> KnownAlbum {
    let year = a.date.as_deref().and_then(|d| d.get(..4));
    KnownAlbum {
        kind: match a.album_type.as_deref() {
            None | Some("album") => 0,
            Some("single" | "ep") => 1,
            Some(_) => 2,
        },
        held: a.held > 0,
        year: year.and_then(|y| y.parse().ok()),
        songs: a.tracks,
        card: Card {
            to: a
                .ours
                .and_then(|e| here(shelf, e))
                .map_or_else(|| To::Album { at: a.at.clone() }, |place| To::Here { place }),
            title: a.title,
            note: year.unwrap_or_default().to_owned(),
            cover: a.cover_url,
            suggested: None,
        },
        at: a.at,
    }
}

/// The library's album a card leads to.
fn ours(card: &Card) -> Option<&str> {
    match &card.to {
        To::Here { place: Place::Album { id } } => Some(id),
        _ => None,
    }
}

impl Shelf {
    fn discography(
        &self,
        artist: Option<ArtistUid>,
        known: &[KnownAlbum],
        how: &Sorting,
        only_ours: bool,
    ) -> Vec<AlbumKind> {
        // This phone's copy of the library doesn't say what kind an album is: until the server does, it is an album.
        let kinds: HashMap<&str, u32> = known.iter().filter_map(|k| Some((ours(&k.card)?, k.kind))).collect();
        let own = artist.and_then(|a| self.library.artist(a)).map(|a| a.albums.as_slice()).unwrap_or_default();
        let own = own.iter().filter_map(|id| {
            let album = self.album(*id)?;
            let kind = kinds.get(album.id.as_str()).copied().unwrap_or_default();
            Some((kind, Keys::of_album(self.library.album(*id)?), OneAlbum::Ours { album }))
        });
        let mut rows: Vec<_> = own.collect();
        if !only_ours || rows.is_empty() {
            let listed: HashSet<String> = rows.iter().filter_map(|(_, _, one)| shown_as(one)).collect();
            let missing = known.iter().filter(|k| !k.held && ours(&k.card).is_none_or(|id| !listed.contains(id)));
            rows.extend(missing.map(|k| {
                let keys = Keys {
                    title: Some(k.card.title.clone()),
                    year: k.year.map(i64::from),
                    songs: k.songs.map(i64::from),
                    ..Keys::default()
                };
                (k.kind, keys, OneAlbum::Elsewhere { card: k.card.clone() })
            }));
        }
        let mut shelves = KINDS.map(|title| AlbumKind { title: title.to_owned(), albums: Vec::new() });
        let sorted = Browsed::Discography.sorted(how, &rows, |r| r.1.clone(), |r, _| (r.0, r.2.clone()));
        for (kind, album) in sorted {
            let kind = usize::try_from(kind).unwrap_or_default().min(KINDS.len() - 1);
            shelves[kind].albums.push(album);
        }
        shelves.into_iter().filter(|s| !s.albums.is_empty()).collect()
    }
}

fn shown_as(one: &OneAlbum) -> Option<String> {
    match one {
        OneAlbum::Ours { album } => Some(album.id.clone()),
        OneAlbum::Elsewhere { .. } => None,
    }
}

/// How two artists belong together, read from this one to the other (`outgoing`) and back (the web's `ties.ts`).
const fn tie(kind: ArtistRelationKind, outgoing: bool) -> &'static str {
    use ArtistRelationKind as Kind;
    match (kind, outgoing) {
        (Kind::MemberOf, true) => "Member of",
        (Kind::MemberOf, false) => "Members",
        (Kind::SubgroupOf, true) => "Part of",
        (Kind::SubgroupOf, false) => "Smaller groups",
        (Kind::RenamedTo, true) => "Later called",
        (Kind::RenamedTo, false) => "Formerly",
        (Kind::FounderOf, true) => "Founded",
        (Kind::FounderOf, false) => "Founded by",
        (Kind::SupportingMusicianOf, true) => "Plays with",
        (Kind::SupportingMusicianOf, false) => "Supporting musicians",
        (Kind::TributeTo, true) => "Tribute to",
        (Kind::TributeTo, false) => "Tributes",
        (Kind::Collaboration, true) => "Collaboration of",
        (Kind::Collaboration, false) => "Collaborations",
        (Kind::IsPerson, true) => "Is",
        (Kind::IsPerson, false) => "Also known as",
        (Kind::SpinOff, true) => "Spun off from",
        (Kind::SpinOff, false) => "Spin-offs",
    }
}

/// Who an artist belongs with. What the library was told of them (`relations`) comes before MusicBrainz's word.
pub fn ties(shelf: &Shelf, relations: Vec<RelationDto>, info: &mut InfoDto) -> Vec<Tie> {
    let mut all: Vec<Tie> = Vec::new();
    for r in relations {
        let what = tie(r.kind, r.outgoing);
        let who = Credited { to: far_or_here(shelf, format!("chorus:{}", r.artist)), name: r.name };
        match all.iter_mut().find(|t| t.what == what) {
            Some(t) => t.who.push(who),
            None => all.push(Tie { what: what.to_owned(), who: vec![who] }),
        }
    }
    let told: [(&str, Vec<CreditedArtistDto>); 2] =
        [("Members", std::mem::take(&mut info.members)), ("Member of", std::mem::take(&mut info.member_of))];
    for (what, who) in told {
        if !who.is_empty() && all.iter().all(|t| t.what != what) {
            all.push(Tie { what: what.to_owned(), who: who.into_iter().map(|c| credited(shelf, c)).collect() });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use serde_json::json;

    use super::*;
    use crate::shelf::tests::shelf;

    /// `ours`: the library's album of that number, whose files are here.
    fn card(title: &str, kind: Option<&str>, year: &str, ours: Option<u128>) -> AlbumCardDto {
        let ours: Option<chorus_domain::id::ReleaseUid> = ours.map(Uid::from_u128);
        serde_json::from_value(json!({
            "at": format!("catalogue:{title}"), "title": title, "date": format!("{year}-11-05"), "album_type": kind,
            "tracks": 13, "ours": ours, "held": u32::from(ours.is_some()), "cover_url": null,
        }))
        .unwrap()
    }

    fn library() -> Shelf {
        let mut shelf = shelf();
        let library = Arc::make_mut(&mut shelf.library);
        for n in [1, 2] {
            library.by_edition.insert(Uid::from_u128(n), Uid::from_u128(n));
        }
        shelf
    }

    /// A line a kind: "Albums: Untrue, Kindred elsewhere".
    fn told(all: &[AlbumKind]) -> Vec<String> {
        let name = |one: &OneAlbum| match one {
            OneAlbum::Ours { album } => album.title.clone(),
            OneAlbum::Elsewhere { card } => format!("{} elsewhere", card.title),
        };
        all.iter()
            .map(|k| format!("{}: {}", k.title, k.albums.iter().map(name).collect::<Vec<_>>().join(", ")))
            .collect()
    }

    fn by(order: &str) -> Sorting {
        Sorting { by: order.into(), reversed: false }
    }

    #[test]
    fn albums_here_and_elsewhere_are_one_list_the_newest_first() {
        let shelf = library();
        let cards = vec![
            card("Live", Some("live"), "2001", None),
            card("Newest", None, "2026", None),
            // Album 2 is a single: the phone alone doesn't know that.
            card("Album 2", Some("single"), "2007", Some(2)),
            card("Old", Some("album"), "1990", None),
            card("Album 1", Some("album"), "1999", Some(1)),
        ];
        let known = all(&shelf, cards, true, None);
        let artist = Some(Uid::from_u128(1));
        let whole = shelf.discography(artist, &known.albums, &by("year"), false);
        assert_eq!(
            told(&whole),
            [
                "Albums: Newest elsewhere, Album 1, Old elsewhere",
                "Singles and EPs: Album 2",
                "Live, compilations and more: Live elsewhere",
            ]
        );
        let named = shelf.discography(artist, &known.albums, &by("title"), false);
        assert_eq!(told(&named)[0], "Albums: Album 1, Newest elsewhere, Old elsewhere");
        let ours = shelf.discography(artist, &known.albums, &by("year"), true);
        assert_eq!(told(&ours), ["Albums: Album 1", "Singles and EPs: Album 2"]);
    }

    #[test]
    fn without_the_server_the_own_albums_are_listed() {
        let shelf = library();
        let own = shelf.discography(Some(Uid::from_u128(1)), &[], &Sorting::default(), false);
        assert_eq!(told(&own), ["Albums: Album 2, Album 1"]);
        assert!(shelf.discography(None, &[], &Sorting::default(), false).is_empty());
    }

    #[test]
    fn an_album_saved_as_streams_stands_once() {
        let shelf = library();
        let mut saved = card("Album 1", None, "1999", Some(1));
        saved.held = 0;
        let known = all(&shelf, vec![saved], true, None);
        let artist = Some(Uid::from_u128(1));
        assert_eq!(told(&shelf.discography(artist, &known.albums, &by("year"), false)), ["Albums: Album 2, Album 1"]);
    }

    #[test]
    fn an_artist_without_own_albums_shows_the_rest_whatever_is_asked_for() {
        let shelf = Shelf::default();
        let known = all(&shelf, vec![card("Untrue", None, "2007", None)], false, Some("nobody answered".into()));
        assert_eq!((known.complete, known.silent.as_str()), (false, ""), "some are told");
        assert_eq!(told(&shelf.discography(None, &known.albums, &by("year"), true)), ["Albums: Untrue elsewhere"]);
        assert_eq!(known.albums[0].card.to, To::Album { at: "catalogue:Untrue".into() });
        assert_eq!(all(&shelf, Vec::new(), false, Some("nobody answered".into())).silent, "Nobody answered.");
    }

    #[test]
    fn what_the_library_was_told_of_a_band_comes_before_what_others_say() {
        let relation = |name: &str, outgoing: bool| {
            serde_json::from_value::<RelationDto>(json!({
                "kind": "member_of", "outgoing": outgoing, "artist": ArtistUid::from_u128(9), "name": name,
                "begin": null, "end": null, "source": "user",
            }))
        };
        let info = || {
            serde_json::from_value::<InfoDto>(json!({
                "mbid": null, "picture": null, "text": null, "links": [],
                "members": [{"name": "Damon Albarn", "at": "musicbrainz:1"}, {"name": "Alex James", "at": null}],
            }))
            .unwrap()
        };
        let alone = ties(&Shelf::default(), Vec::new(), &mut info());
        let to: Vec<_> = alone[0].who.iter().map(|c| c.to.clone()).collect();
        assert_eq!(alone[0].what, "Members");
        assert_eq!(to, [To::Artist { at: "musicbrainz:1".into() }, To::Artist { at: "name:Alex James".into() }]);
        let both = ties(&Shelf::default(), vec![relation("Graham Coxon", false).unwrap()], &mut info());
        let said: Vec<_> = both.iter().map(|t| (t.what.as_str(), t.who.len())).collect();
        assert_eq!(said, [("Members", 1)]);
    }
}
