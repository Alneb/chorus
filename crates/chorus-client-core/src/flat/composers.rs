//! The composers of the library and their songs, from the credits the mirror's recordings carry.

use std::collections::{HashMap, HashSet};

use chorus_domain::catalog::CreditRole;
use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseUid, TrackUid};
use chorus_domain::key::{KeyKind, sort_key};
use chorus_search::romanise;
use chorus_wire::catalog::{ArtistProfile, EditionPage, RecordingPage};
use chorus_wire::genres::ComposerDto;
use chorus_wire::library::{Page, TrackDto};

use super::{holds_hidden, tracks};
use crate::mirror::{DocKey, DocKind, Mirror, MirrorError};
use crate::reads::{ReadError, ReadResult, page_size};
use crate::sorting::sorts_as;

/// The songs that can play, of the editions the library lists, edition by edition as the server has them
/// (the ids are in the order they were made), in the order each prints them.
async fn printed(mirror: &Mirror) -> Result<Vec<(ReleaseUid, RecordingUid, TrackUid)>, MirrorError> {
    let mut editions: Vec<EditionPage> = mirror.list_all(DocKind::Edition).await?;
    editions.retain(|e| e.edition.owned && !e.edition.hidden);
    editions.sort_unstable_by_key(|e| e.edition.id);
    let songs = editions.iter().flat_map(|e| {
        let of = e.media.iter().flat_map(|m| &m.tracks).filter(|t| t.playable);
        of.map(|t| (e.edition.id, t.recording, t.id))
    });
    Ok(songs.collect())
}

async fn recordings(mirror: &Mirror) -> Result<Vec<RecordingPage>, MirrorError> {
    let mut all: Vec<RecordingPage> = mirror.list_all(DocKind::Recording).await?;
    all.retain(|r| r.owned && !r.hidden);
    Ok(all)
}

/// Everyone who wrote a song of the library, by name.
pub async fn composers(mirror: &Mirror) -> ReadResult<Vec<ComposerDto>> {
    let mut on: HashMap<RecordingUid, Vec<ReleaseUid>> = HashMap::new();
    for (edition, recording, _) in printed(mirror).await? {
        on.entry(recording).or_default().push(edition);
    }
    let mut all: HashMap<ArtistUid, (String, u32, HashSet<ReleaseUid>)> = HashMap::new();
    for r in recordings(mirror).await? {
        let Some(editions) = on.get(&r.id) else { continue };
        let mut told = HashSet::new();
        // Several sources may name the same one.
        for who in r.roles.iter().filter(|w| w.role == CreditRole::Composer && told.insert(w.artist)) {
            let (_, songs, albums) = all.entry(who.artist).or_insert_with(|| (who.name.clone(), 0, HashSet::new()));
            *songs += u32::try_from(editions.len()).unwrap_or(0);
            albums.extend(editions);
        }
    }
    if holds_hidden(mirror).await? {
        let artists: Vec<ArtistProfile> = mirror.list_all(DocKind::Artist).await?;
        for hidden in artists.iter().filter(|a| a.hidden) {
            all.remove(&hidden.id);
        }
    }
    let one = |(id, (name, songs, albums)): (ArtistUid, (String, u32, HashSet<ReleaseUid>))| ComposerDto {
        id,
        name,
        songs,
        albums: u32::try_from(albums.len()).unwrap_or(u32::MAX),
        picture_url: None,
    };
    let mut list: Vec<ComposerDto> = all.into_iter().map(one).collect();
    // Of a name in another script the artist's page knows what it is sorted by.
    let mut by: HashMap<ArtistUid, String> = HashMap::new();
    for c in list.iter().filter(|c| romanise(&c.name).is_some()) {
        if let Some(artist) = mirror.get::<ArtistProfile>(DocKey::Artist(c.id)).await? {
            by.insert(c.id, sorts_as(&artist).into_owned());
        }
    }
    list.sort_by_cached_key(|c| (sort_key(by.get(&c.id).unwrap_or(&c.name), KeyKind::Artist), c.id));
    Ok(list)
}

/// One page of the songs a composer wrote, album by album.
pub async fn composer_tracks(
    mirror: &Mirror,
    composer: ArtistUid,
    offset: u32,
    limit: Option<u32>,
) -> ReadResult<Page<TrackDto>> {
    let limit = page_size(limit);
    let wrote = |r: &RecordingPage| r.roles.iter().any(|w| w.role == CreditRole::Composer && w.artist == composer);
    let theirs: HashSet<RecordingUid> = recordings(mirror).await?.iter().filter(|r| wrote(r)).map(|r| r.id).collect();
    if theirs.is_empty() {
        return Err(ReadError::NotFound);
    }
    let all = printed(mirror).await?;
    let here = all.iter().filter(|(_, r, _)| theirs.contains(r)).map(|(_, _, t)| *t);
    let ids: Vec<TrackUid> = here.skip(offset as usize).take(limit as usize).collect();
    Ok(Page { items: tracks(mirror, &ids).await?, offset, limit, next: None })
}
