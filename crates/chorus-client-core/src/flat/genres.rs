//! The genres of the library, their songs and albums, from what the server last told of them.

use chorus_domain::id::GenreUid;
use chorus_wire::catalog::EditionPage;
use chorus_wire::genres::{GenreDto, GenreSongs, shown_album};
use chorus_wire::library::{AlbumDto, Page, TrackDto};

use super::{head, tracks, year};
use crate::mirror::{DocKey, Mirror};
use crate::reads::{ReadError, ReadResult, page_size};

/// Every genre, by name, with the cover of one of its albums.
pub async fn genres(mirror: &Mirror) -> ReadResult<Vec<GenreDto>> {
    let all = mirror.genres().await?.ok_or(ReadError::NotFound)?;
    let mut list = Vec::with_capacity(all.len());
    for mut g in all {
        if let Some(album) = shown_album(g.genre.id, &g.albums) {
            let page = mirror.get::<EditionPage>(DocKey::Edition(album)).await?;
            g.genre.cover_url = page.and_then(|p| p.edition.cover_url);
        }
        list.push(g.genre);
    }
    Ok(list)
}

async fn one(mirror: &Mirror, genre: GenreUid) -> ReadResult<GenreSongs> {
    let all = mirror.genres().await?.unwrap_or_default();
    all.into_iter().find(|g| g.genre.id == genre).ok_or(ReadError::NotFound)
}

/// One page of a genre's songs, album by album.
pub async fn genre_tracks(
    mirror: &Mirror,
    genre: GenreUid,
    offset: u32,
    limit: Option<u32>,
) -> ReadResult<Page<TrackDto>> {
    let (all, limit) = (one(mirror, genre).await?.tracks, page_size(limit));
    let page: Vec<_> = all.into_iter().skip(offset as usize).take(limit as usize).collect();
    Ok(Page { items: tracks(mirror, &page).await?, offset, limit, next: None })
}

/// One page of the albums with a song of a genre, by title.
pub async fn genre_albums(
    mirror: &Mirror,
    genre: GenreUid,
    offset: u32,
    limit: Option<u32>,
) -> ReadResult<Page<AlbumDto>> {
    let (all, limit) = (one(mirror, genre).await?.albums, page_size(limit));
    let mut items = Vec::new();
    for id in all.into_iter().skip(offset as usize).take(limit as usize) {
        // Taken out since: left out.
        if let Some(page) = mirror.get::<EditionPage>(DocKey::Edition(id)).await? {
            items.push(head(&page, year(mirror, &page).await?));
        }
    }
    Ok(Page { items, offset, limit, next: None })
}
