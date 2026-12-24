//! Entries a client of another API describes (ListenBrainz's JSPF): each matched to the library as a
//! playlist file's are, or kept with the words it came with until its song is found.

use chorus_domain::playlist::EntryHints;
use chorus_store::{EntryFacts, NewEntry};

use super::sync::{SyncError, match_hints};
use crate::error::{Result, ServiceError};
use crate::playlists::Playlists;
use crate::scrobble::ScrobbleError;
use crate::scrobble::resolve::FindCache;

fn said(e: SyncError) -> ServiceError {
    match e {
        SyncError::Store(e) | SyncError::Scrobble(ScrobbleError::Store(e)) => e.into(),
        e => ServiceError::Refused(e.to_string()),
    }
}

impl Playlists<'_> {
    /// New entries for these songs, in order. One the library lacks needs a title: an id alone could be
    /// neither shown nor looked for.
    pub async fn entries_described(&self, songs: Vec<EntryHints>) -> Result<Vec<NewEntry>> {
        let mut cache = FindCache::default();
        let mut entries = Vec::with_capacity(songs.len());
        for mut hints in songs {
            // A path a client writes is none of ours.
            hints.location = None;
            let matched = match_hints(self.store, &hints, &mut cache).await.map_err(said)?;
            if matched.recording().is_none() && hints.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
                let id = hints.recording_mbid.as_deref().unwrap_or("without an id");
                return Err(ServiceError::Refused(format!(
                    "the library doesn't have recording {id}: send its title and creator too"
                )));
            }
            entries.push(NewEntry { matched, hints });
        }
        let found: Vec<_> = entries.iter().filter_map(|e| e.matched.recording()).collect();
        let facts = self.store.entry_facts(&found).await?;
        for e in &mut entries {
            if let Some(known) = e.matched.recording().and_then(|r| facts.get(&r)).map(EntryFacts::hints) {
                e.hints = known;
            }
        }
        Ok(entries)
    }
}
