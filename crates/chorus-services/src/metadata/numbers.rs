//! Which place each song has on its album: the album's whole list is looked up once and kept
//! (`album_list`), and the songs without a number take theirs from it (`chorus_store::album_list`).
//!
//! The catalogue and MusicBrainz are asked, never a streaming service: a provider's list is used only
//! where a page asked for it and it was kept.

use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_store::{AlbumList, ListedSong, Numbered, ReleaseFacts};
use tracing::info;

use super::{Metadata, MetadataError};

/// What a pass over albums did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NumberReport {
    pub albums: u32,
    pub numbered: u32,
    /// Streams that left an album for a single of their own.
    pub moved: u32,
    pub unknown: u32,
    /// Why the pass stopped early.
    pub stopped: Option<String>,
}

/// A record's songs as they are kept.
fn songs_of(r: &Record) -> Vec<ListedSong> {
    r.tracks
        .iter()
        .filter_map(|t| {
            Some(ListedSong {
                disc: t.disc,
                number: t.track_position,
                title: t.title.clone().filter(|t| !t.trim().is_empty())?,
                artists: t.artists.clone(),
                ms: t.length.map(|l| l.ms),
                isrcs: t.isrcs.clone(),
                mbid: t.mbid.clone().filter(|_| r.reference.source == Source::MusicBrainz),
                stream: None,
                explicit: false,
            })
        })
        .collect()
}

/// The record a kept list was read from; `None` for a provider's.
fn record_of(list: &AlbumList) -> Option<RecordRef> {
    let (source, album) = list.from.as_ref()?;
    let (source, kind) = match Source::parse(source)? {
        s @ Source::MusicBrainz => (s, RecordKind::Release),
        s @ Source::Catalogue => (s, RecordKind::Album),
        _ => return None,
    };
    RecordRef::new(source, kind, album).ok()
}

impl Metadata {
    /// The whole album `ours` is, as it was found the first time or as it is found now. `Err` in the
    /// answer's place says a source couldn't be asked. `None`: no source knows it surely; that too is
    /// kept, and asked again after a week.
    pub async fn list_of(&self, ours: &ReleaseFacts) -> Result<Option<Record>, MetadataError> {
        let release = Id::from_raw(ours.release);
        let kept = self.store.album_list(release, crate::scrobble::now()).await?;
        if let Some(reference) = kept.as_ref().and_then(record_of)
            && let Ok(Some(record)) = self.record(&reference).await
        {
            return Ok(Some(record));
        }
        // A provider's list stays until a source of names knows better; asking by name is once.
        let by_name = kept.as_ref().is_none_or(|k| k.stale);
        let found = self.whole_album(ours, by_name).await?;
        if found.is_some() || by_name && kept.as_ref().is_none_or(|k| k.from.is_none()) {
            let songs = found.as_ref().map(songs_of).unwrap_or_default();
            let list = found.as_ref().filter(|_| !songs.is_empty());
            let list = list.map(|r| (r.reference.source.as_str(), r.reference.external_id(), songs.as_slice()));
            let mut tx = self.store.write().await?;
            tx.put_album_list(release, list).await?;
            tx.commit().await?;
        }
        Ok(found)
    }

    /// Give an album's songs the numbers they lack, asking for its list if nobody did.
    pub async fn number_album(&self, release: Id<Release>) -> Result<Numbered, MetadataError> {
        let Some(ours) = self.store.release_facts(release.raw()).await? else { return Ok(Numbered::default()) };
        if ours.query.tracks.iter().all(|t| t.track_position.is_some()) {
            return Ok(Numbered::default());
        }
        self.list_of(&ours).await?;
        let mut tx = self.store.write().await?;
        let done = tx.number_from_list(release).await?;
        tx.commit().await?;
        Ok(done)
    }

    /// One pass over the albums with songs that have no number, the library's first. Stops at the first
    /// passing failure; the next pass goes on. `true` in the caller's hands: there may be more.
    pub async fn number_pass(&self, limit: u32) -> Result<NumberReport, MetadataError> {
        let mut report = NumberReport::default();
        for release in self.store.releases_to_number(crate::scrobble::now(), limit).await? {
            match self.number_album(release).await {
                Ok(done) => {
                    report.albums += 1;
                    report.numbered += done.numbered;
                    report.moved += done.moved;
                    report.unknown += done.unknown;
                }
                Err(e) if e.is_passing() => {
                    report.stopped = Some(e.to_string());
                    break;
                }
                // One album that can't be asked about keeps nobody else's from its numbers.
                Err(MetadataError::Source(e)) => {
                    info!(error = %e, release = release.raw(), "an album's list can't be asked for");
                    let mut tx = self.store.write().await?;
                    tx.put_album_list(release, None).await?;
                    tx.number_from_list(release).await?;
                    tx.commit().await?;
                }
                Err(e) => return Err(e),
            }
        }
        let heard = self.store.place_heard_albums().await?;
        if heard > 0 {
            info!(songs = heard, "streamed songs went onto the album their listens name");
        }
        // Also what an upload, a download or an edit since the last pass changed.
        let placed = self.store.place_listed_songs().await?;
        if placed > 0 {
            info!(songs = placed, "albums got the songs they had on a single only");
        }
        if report.albums > 0 || report.stopped.is_some() {
            info!(
                albums = report.albums,
                numbered = report.numbered,
                moved = report.moved,
                unknown = report.unknown,
                stopped = report.stopped.as_deref().unwrap_or(""),
                "songs without a number"
            );
        }
        Ok(report)
    }
}
