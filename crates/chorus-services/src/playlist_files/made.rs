//! Playlists another service made for a user (ListenBrainz's weeklies, DISCOVERY.md §12) [G-180]:
//! taken once each, as external playlists in a folder of their own. Their songs are matched like any
//! import's; what the library lacks is looked up when it is played. And those chorus makes itself
//! ([`refresh`]), whose songs come from outside too.

use chorus_domain::id::{PlaylistId, UserId};
use chorus_domain::playlist::{EntryHints, Generator};
use chorus_domain::time::UnixMs;
use chorus_store::{NewEntry, Place, Store};

use super::import::date_entries;
use super::sync::{SyncError, match_hints};
use super::{Format, read};
use crate::scrobble::resolve::FindCache;

/// Whether `owner` neither has nor deleted the playlist of this address.
pub async fn is_new(store: &Store, owner: UserId, uri: &str) -> Result<bool, SyncError> {
    Ok(store.playlist_by_source(owner, uri).await?.is_none() && !store.import_deleted(owner, &[uri, ""]).await?)
}

/// Take the playlist `jspf` of address `uri`. It leaves the lists at `until`. `None`: there is nothing
/// in it, or it isn't JSPF.
pub async fn take(
    store: &Store,
    owner: UserId,
    folder: &str,
    (uri, jspf): (&str, &str),
    until: Option<UnixMs>,
) -> Result<Option<PlaylistId>, SyncError> {
    let Some(doc) = read(Format::Jspf, jspf.as_bytes()).filter(|d| !d.entries.is_empty()) else { return Ok(None) };
    let (mut cache, mut entries) = (FindCache::default(), Vec::with_capacity(doc.entries.len()));
    for e in &doc.entries {
        let hints = e.hints.clone();
        entries.push(NewEntry { matched: match_hints(store, &hints, &mut cache).await?, hints });
    }
    let name = doc.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(folder).replace('/', "∕");
    let mut tx = store.write().await?;
    let at = tx.ensure_playlist_folders(owner, &[folder]).await?;
    let playlist = tx.create_external_playlist(owner, at, &name, uri).await?;
    tx.add_playlist_entries(owner, playlist, Place::End, &entries).await?;
    if let Some(until) = until {
        tx.retire_playlist_at(playlist, until).await?;
    }
    tx.commit().await?;
    date_entries(store, playlist, &doc).await?;
    Ok(Some(playlist))
}

/// Fill the playlist chorus makes for `owner` with these songs, in place of those it had; it is made
/// when they have none.
pub async fn refresh(
    store: &Store,
    owner: UserId,
    generator: Generator,
    name: &str,
    songs: Vec<EntryHints>,
) -> Result<(), SyncError> {
    let (mut cache, mut entries) = (FindCache::default(), Vec::with_capacity(songs.len()));
    for hints in songs {
        entries.push(NewEntry { matched: match_hints(store, &hints, &mut cache).await?, hints });
    }
    let there = store.generated_playlist(owner, generator).await?;
    let mut tx = store.write().await?;
    let playlist = match there {
        Some(p) => p,
        None => tx.create_generated_playlist(owner, generator, name).await?,
    };
    tx.refresh_generated_playlist(playlist, &entries).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chorus_store::testutil::store;

    use super::*;

    /// Ours is made once and filled again, whatever its owner called it since.
    #[tokio::test]
    async fn a_playlist_of_ours_is_filled_again_in_place() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let song = |title: &str| EntryHints {
            title: Some(title.into()),
            artist: Some("Burial".into()),
            ..EntryHints::default()
        };
        let radar = Generator::ReleaseRadar;
        refresh(&store, me, radar, "Release Radar", vec![song("Dreamfear"), song("Boy Sent From Above")])
            .await
            .unwrap();
        let p = store.generated_playlist(me, radar).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        tx.rename_playlist(me, p, "New music").await.unwrap();
        tx.commit().await.unwrap();
        refresh(&store, me, radar, "Release Radar", vec![song("Unite")]).await.unwrap();
        assert_eq!(store.generated_playlist(me, radar).await.unwrap(), Some(p));
        assert_eq!(store.playlist(me, p).await.unwrap().name, "New music");
        let titles: Vec<_> =
            store.playlist_entries(me, p).await.unwrap().into_iter().map(|e| e.hints.title.unwrap()).collect();
        assert_eq!(titles, ["Unite"]);
    }

    /// A week's list is there for its time and then leaves; nothing brings it back.
    #[tokio::test]
    async fn a_weekly_playlist_comes_once_and_retires() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let uri = "https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c";
        let jspf = r#"{"playlist":{"title":"Weekly Jams","date":"2025-03-10T00:01:02+00:00","track":[{"title":"Raver","creator":"Burial"}]}}"#;
        assert!(is_new(&store, me, uri).await.unwrap());
        let until = UnixMs(1_000);
        let p = take(&store, me, "ListenBrainz", (uri, jspf), Some(until)).await.unwrap().unwrap();
        assert!(!is_new(&store, me, uri).await.unwrap());
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.retire_playlists(UnixMs(999)).await.unwrap(), 0);
        tx.commit().await.unwrap();
        let lists = store.playlists(me).await.unwrap();
        assert_eq!(
            lists.iter().map(|p| p.created_at.date()).collect::<Vec<_>>(),
            ["2025-03-10"],
            "made there, not here"
        );
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.retire_playlists(until).await.unwrap(), 1);
        assert_eq!(tx.retire_playlists(until).await.unwrap(), 0, "once");
        tx.commit().await.unwrap();
        assert_eq!(store.playlists(me).await.unwrap().len(), 0);
        assert_eq!(store.playlist_entries(me, p).await.unwrap().len(), 1, "what was in it stays");
        assert!(!is_new(&store, me, uri).await.unwrap());
    }
}
