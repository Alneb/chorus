//! Kept best guesses judged again from the rows they were chosen from: a rule that has become stricter
//! holds for the old ones at once, and no provider is asked.

use chorus_domain::link::StreamLookup;
use chorus_domain::stream_match::Aliases;

use super::Scrobbles;
use super::streams::readings;
use crate::discover::Discover;
use crate::discover::hits::kept_hits;
use crate::discover::identify::{Identified, NotFound, add_library_names};
use crate::error::Result;

/// Whether the verdict is that none of the rows can be the song, or that no song was named.
const fn none_fits(found: &Identified) -> bool {
    matches!(found, Identified::NotFound(NotFound::NoResult | NotFound::NoName))
}

impl Scrobbles {
    /// Drop the guesses for playlist songs and listens none of whose rows could be the song. How many went. A guess
    /// whose rows can't be read is left alone.
    pub async fn judge_guesses_again(&self, discover: &Discover) -> Result<u32> {
        let mut gone = 0;
        for (entry, hints, others) in self.store.open_entry_guesses().await? {
            let rows = kept_hits(&others);
            if rows.is_empty() {
                continue;
            }
            let mut names = Aliases::default();
            if let Some(artist) = &hints.artist {
                add_library_names(&self.store, artist, &mut names).await?;
            }
            if none_fits(&discover.judge_kept(&hints, &names, &rows).await) {
                self.store.note_entry_lookup(entry, super::now(), StreamLookup::NoResult).await?;
                gone += 1;
            }
        }
        for (user, key, others) in self.store.open_text_guesses().await? {
            let rows = kept_hits(&others);
            let Some(text) = self.store.text_of_key(user, &key).await? else { continue };
            if rows.is_empty() {
                continue;
            }
            let known = self.store.mb_cached(&key).await?;
            let names = self.names_for(&text, known.as_ref()).await?;
            let mut fits = false;
            for asked in readings(&text, known.as_ref()) {
                fits = fits || !none_fits(&discover.judge_kept(&asked, &names, &rows).await);
            }
            if !fits {
                self.note(user, &key, StreamLookup::NoResult).await?;
                gone += 1;
            }
        }
        Ok(gone)
    }
}
