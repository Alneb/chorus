//! Kept best guesses judged again from the rows they were chosen from: a rule that has become stricter
//! holds for the old ones at once, and no provider is asked.

use chorus_domain::id::RecordingId;
use chorus_domain::link::StreamLookup;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::RemoteRef;
use chorus_domain::stream_match::Aliases;
use chorus_providers::stream::RemoteHit;
use chorus_store::KeptGuess;

use super::Scrobbles;
use super::streams::readings;
use crate::discover::hits::kept_hits;
use crate::discover::identify::{Identified, best_guessed, names_of};
use crate::error::Result;
use crate::guess::best_guess;
use crate::playlists::Finder;

/// The rows that may be the song.
fn fitting(found: Identified) -> Vec<RemoteHit> {
    match found {
        Identified::Sure(hit) => vec![*hit],
        Identified::Unsure { hits, .. } => hits,
        Identified::NotFound(_) => Vec::new(),
    }
}

/// What today's rules say of a kept guess.
enum Again {
    Stays,
    /// None of its rows may stand for the song.
    Goes,
    /// Another of its rows does better.
    Changes(KeptGuess),
}

impl Scrobbles {
    /// Judge the guesses for playlist songs and listens again: one none of whose rows may be the song goes, and one
    /// that another of its rows does better changes to it. How many did. A guess whose rows can't be read is left
    /// alone.
    pub async fn judge_guesses_again(&self, with: Finder<'_>) -> Result<u32> {
        let mut done = 0;
        for (entry, hints, guess) in self.store.open_entry_guesses().await? {
            let names = names_of(&self.store, &hints).await?;
            match self.judge_guess(with, &guess, std::slice::from_ref(&hints), &names).await? {
                Again::Stays => continue,
                Again::Goes => self.store.note_entry_lookup(entry, super::now(), StreamLookup::NoResult).await?,
                Again::Changes(better) => {
                    crate::services::write(&self.store, async |tx| tx.keep_entry_guess(entry, &better).await).await?;
                }
            }
            done += 1;
        }
        for (user, key, guess) in self.store.open_text_guesses().await? {
            let Some(text) = self.store.text_of_key(user, &key).await? else { continue };
            let known = self.store.mb_cached(&key).await?;
            let names = self.names_for(&text, known.as_ref()).await?;
            match self.judge_guess(with, &guess, &readings(&text, known.as_ref()), &names).await? {
                Again::Stays => continue,
                Again::Goes => self.note(user, &key, StreamLookup::NoResult).await?,
                Again::Changes(better) => {
                    crate::services::write(&self.store, async |tx| tx.keep_text_guess(user, &key, &better).await)
                        .await?;
                }
            }
            done += 1;
        }
        Ok(done)
    }

    async fn judge_guess(
        &self,
        with: Finder<'_>,
        guess: &KeptGuess,
        asked: &[EntryHints],
        names: &Aliases,
    ) -> Result<Again> {
        let rows = kept_hits(&guess.others);
        if rows.is_empty() {
            return Ok(Again::Stays);
        }
        // Only those: a service's own song is trusted before an upload, and stood for one it had nothing in common with.
        let mut fit: Vec<RemoteHit> = Vec::new();
        for one in asked {
            for hit in fitting(with.discover.judge_kept(one, names, &rows).await) {
                if fit.iter().all(|f| f.target != hit.target) {
                    fit.push(hit);
                }
            }
        }
        let Some(best) = best_guessed(asked, names, &fit) else { return Ok(Again::Goes) };
        if self.plays(best).await? == Some(guess.recording) {
            return Ok(Again::Stays);
        }
        Ok(best_guess(&self.store, with, &fit, asked, names).await?.map_or(Again::Goes, Again::Changes))
    }

    /// The song `hit` plays here.
    async fn plays(&self, hit: &RemoteHit) -> Result<Option<RecordingId>> {
        match &hit.target {
            RemoteRef::Track { stream, .. } => Ok(self.store.recording_of_stream(stream).await?),
            RemoteRef::Album(_) | RemoteRef::Artist(_) => Ok(None),
        }
    }
}
