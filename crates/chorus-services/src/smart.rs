//! Smart playlists [G-117]: their songs are picked here (`chorus_domain::smart` over the store's
//! facts) and kept as the playlist's entries, when its rules change and on a sweep.

use chorus_domain::id::{PlaylistFolderId, PlaylistId, RecordingId, UserId};
use chorus_domain::smart::{SmartRules, SongFacts};
use chorus_store::{Asked, SmartPlaylist, StoreError};

use crate::Services;
use crate::error::Result;
use crate::scrobble::now;
use crate::services::{area, write};

area!(
    /// Playlists that rules fill.
    Smart,
    smart
);

fn asked(rules: &SmartRules) -> Asked {
    let (genres, composers) = rules.asks();
    Asked { genres, composers }
}

impl Smart<'_> {
    /// A new one, with its songs. A guest's is refused: it would show what they don't reach.
    pub async fn create(
        &self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        name: &str,
        rules: SmartRules,
    ) -> Result<PlaylistId> {
        let id = write(self.store, async |tx| tx.create_smart_playlist(owner, folder, name, &rules).await).await?;
        self.fill(&SmartPlaylist { id, owner, rules }).await?;
        Ok(id)
    }

    /// Other rules, and the songs that meet them (owner only).
    pub async fn set_rules(&self, user: UserId, playlist: PlaylistId, rules: SmartRules) -> Result<()> {
        write(self.store, async |tx| tx.set_smart_rules(user, playlist, &rules).await).await?;
        self.fill(&SmartPlaylist { id: playlist, owner: user, rules }).await?;
        Ok(())
    }

    /// The rules of a playlist the caller sees; `None`: it has none.
    pub async fn rules(&self, user: UserId, playlist: PlaylistId) -> Result<Option<SmartRules>> {
        if self.store.playlist_access(user, playlist).await?.is_none() {
            return Err(StoreError::NotFound("playlist").into());
        }
        Ok(self.store.smart_rules(playlist).await?)
    }

    /// The songs these rules would hold now.
    pub async fn preview(&self, user: UserId, rules: &SmartRules) -> Result<Vec<RecordingId>> {
        rules.check().map_err(|e| StoreError::Refused(e.to_string()))?;
        Ok(rules.pick(&self.store.smart_songs(user, asked(rules)).await?, now(), 0))
    }

    /// Fill one again; nothing when it has no rules.
    pub(crate) async fn fill_one(&self, playlist: PlaylistId) -> Result<()> {
        let place = self.store.playlist_place(playlist).await?.ok_or(StoreError::NotFound("playlist"))?;
        if let Some(rules) = self.store.smart_rules(playlist).await? {
            self.fill(&SmartPlaylist { id: playlist, owner: place.owner, rules }).await?;
        }
        Ok(())
    }

    async fn fill(&self, p: &SmartPlaylist) -> Result<bool> {
        let songs = self.store.smart_songs(p.owner, asked(&p.rules)).await?;
        self.fill_from(p, &songs).await
    }

    async fn fill_from(&self, p: &SmartPlaylist, songs: &[SongFacts]) -> Result<bool> {
        let picked = p.rules.pick(songs, now(), p.id.raw().unsigned_abs());
        let held: std::collections::HashSet<RecordingId> = self
            .store
            .playlist_entries(p.owner, p.id)
            .await?
            .into_iter()
            .filter_map(|e| e.matched.recording())
            .collect();
        let new: Vec<RecordingId> = picked.iter().copied().filter(|r| !held.contains(r)).collect();
        let facts = self.store.entry_facts(&new).await?;
        write(self.store, async |tx| tx.fill_smart_playlist(p.id, &picked, &facts).await).await
    }

    /// Fill every smart playlist again; how many changed. A person's songs are read once for all theirs.
    pub async fn fill_all(&self) -> Result<u32> {
        let all = self.store.smart_playlists().await?;
        let mut changed = 0;
        for of_one in all.chunk_by(|a, b| a.owner == b.owner) {
            let Some(first) = of_one.first() else { continue };
            let asked = of_one.iter().map(|p| asked(&p.rules)).fold(Asked::default(), |a, b| Asked {
                genres: a.genres || b.genres,
                composers: a.composers || b.composers,
            });
            let owners = self.store.smart_songs(first.owner, asked);
            let songs = Services::new(self.store).as_seen_by(first.owner, owners).await??;
            for p in of_one {
                match self.fill_from(p, &songs).await {
                    Ok(c) => changed += u32::from(c),
                    // Deleted in between, or one bad list: the others are still filled.
                    Err(e) => tracing::warn!(playlist = p.id.raw(), error = %e, "a smart playlist could not be filled"),
                }
            }
        }
        Ok(changed)
    }
}
