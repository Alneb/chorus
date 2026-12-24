//! Texts in other scripts, in Latin letters: an artist's own romanised name where one is known, else
//! a reading (`chorus_search::romanise`).

use crate::error::{Result, ServiceError};
use crate::services::area;
use chorus_domain::key::NameKey;

/// What a name is sorted by, for an adapter that says so itself.
pub use chorus_search::reading;

area! {
    /// Readings of texts in other scripts.
    Romanise, romanise
}

impl Romanise<'_> {
    pub async fn texts(self, texts: Vec<String>) -> Result<Vec<Option<String>>> {
        // The dictionary takes milliseconds a line: off the async threads.
        let (texts, mut read) = tokio::task::spawn_blocking(move || {
            let read: Vec<_> = texts.iter().map(|t| chorus_search::romanise(t)).collect();
            (texts, read)
        })
        .await
        .map_err(|e| ServiceError::Refused(format!("romanising broke off: {e}")))?;
        for (text, latin) in texts.iter().zip(&mut read).filter(|(_, latin)| latin.is_some()) {
            if let Some(own) = self.store.romanised_artist(&NameKey::artist(text)).await? {
                *latin = Some(own);
            }
        }
        Ok(read)
    }
}
