//! The albums most of which the server has as files, and the songs each lacks; the web's Tidy up lists the same.

use std::collections::BTreeSet;
use std::sync::Arc;

use chorus_wire::library::{HoleDto, HoledAlbumDto};

use crate::app::Chorus;
use crate::beyond::fill;
use crate::shelf::Shelf;
use crate::views::{Place, Trouble};

/// An album with some of its songs here.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HoledAlbum {
    /// The edition: what `own_edition` takes.
    pub id: String,
    /// Its page, once this phone knows the album.
    pub place: Option<Place>,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub have: u32,
    pub all: u32,
    /// `2 “Two”, 4 to 6`.
    pub lacks: String,
}

#[uniffi::export]
impl Chorus {
    pub async fn holed_albums(self: Arc<Self>) -> Result<Vec<HoledAlbum>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let all = live.session.client.api().holed_albums().await.map_err(Trouble::of)?;
            let shelf = live.shelf();
            Ok(all.iter().map(|a| shown(&shelf, a)).collect())
        })
        .await
    }

    /// Have the server download what an edition lacks. What to tell the person.
    pub async fn own_edition(self: Arc<Self>, id: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        let edition = id.parse().map_err(Trouble::of)?;
        self.on_core(async move { fill(&live, edition).await }).await
    }
}

fn shown(shelf: &Shelf, a: &HoledAlbumDto) -> HoledAlbum {
    HoledAlbum {
        id: a.album.id.to_string(),
        place: shelf.library.by_edition.get(&a.album.id).map(|g| Place::Album { id: g.to_string() }),
        title: a.album.name.clone(),
        artist: a.album.artist.clone(),
        cover: Some(a.album.id.to_string()),
        have: a.have,
        all: a.have.saturating_add(u32::try_from(a.holes.len()).unwrap_or(u32::MAX)),
        lacks: lacks(&a.holes),
    }
}

/// As many are told as fit a few lines; the album's page has them all.
const SAID: usize = 6;

/// By name where one is known, else by number, runs together (the web's `holes.ts` says the same).
fn lacks(holes: &[HoleDto]) -> String {
    struct Part<'a> {
        disc: u32,
        from: u32,
        to: u32,
        title: Option<&'a str>,
    }
    let discs = holes.iter().map(|h| h.disc).collect::<BTreeSet<_>>().len() > 1 || holes.iter().any(|h| h.disc > 1);
    let mut parts: Vec<Part<'_>> = Vec::new();
    for h in holes {
        let title = h.title.as_deref().filter(|t| !t.is_empty());
        match parts.last_mut() {
            Some(last)
                if title.is_none()
                    && last.title.is_none()
                    && last.disc == h.disc
                    && last.to.checked_add(1) == Some(h.number) =>
            {
                last.to = h.number;
            }
            _ => parts.push(Part { disc: h.disc, from: h.number, to: h.number, title }),
        }
    }
    let said = parts.iter().take(SAID).map(|p| {
        let number = if p.from == p.to { p.from.to_string() } else { format!("{} to {}", p.from, p.to) };
        let title = p.title.map(|t| format!(" “{t}”")).unwrap_or_default();
        let disc = if discs { format!(" (disc {})", p.disc) } else { String::new() };
        format!("{number}{title}{disc}")
    });
    let said = said.collect::<Vec<_>>().join(", ");
    match parts.len().saturating_sub(SAID) {
        0 => said,
        more => format!("{said} and {more} more"),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::{ReleaseGroupUid, Uid};
    use chorus_wire::library::AlbumDto;

    use super::*;

    fn hole(number: u32, title: Option<&str>, disc: u32) -> HoleDto {
        HoleDto { disc, number, title: title.map(Into::into) }
    }

    #[test]
    fn songs_an_album_lacks_are_named_or_counted_in_runs() {
        let of = |numbers: &[u32]| numbers.iter().map(|n| hole(*n, None, 1)).collect::<Vec<_>>();
        let mut some = vec![hole(2, Some("Two"), 1)];
        some.extend(of(&[4, 5, 6, 9]));
        assert_eq!(lacks(&some), "2 “Two”, 4 to 6, 9");
        assert_eq!(lacks(&[hole(3, None, 1), hole(1, None, 2)]), "3 (disc 1), 1 (disc 2)");
        assert_eq!(lacks(&of(&[1, 3, 5, 7, 9, 11, 13, 15])), "1, 3, 5, 7, 9, 11 and 2 more");
        assert_eq!(lacks(&[]), "");
    }

    #[test]
    fn an_album_leads_to_its_page_once_the_phone_knows_it() {
        let mut shelf = crate::shelf::tests::shelf();
        Arc::make_mut(&mut shelf.library).by_edition.insert(Uid::from_u128(7), Uid::from_u128(1));
        let of = |edition: u128| HoledAlbumDto {
            album: AlbumDto {
                id: Uid::from_u128(edition),
                name: "Album".into(),
                artist: "Someone".into(),
                artist_id: None,
                year: None,
                track_count: 5,
                duration_ms: 0,
                cover_url: None,
                files: None,
            },
            have: 5,
            holes: vec![hole(6, None, 1), hole(7, None, 1)],
        };
        let known = shown(&shelf, &of(7));
        let page = Place::Album { id: ReleaseGroupUid::from_u128(1).to_string() };
        assert_eq!((known.place, known.have, known.all), (Some(page), 5, 7));
        assert_eq!(shown(&shelf, &of(8)).place, None);
    }
}
