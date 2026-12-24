//! The YouTube cookies an administrator may upload (DISCOVERY.md §4). The content only passes through here.

use chorus_domain::secret::Secret;
pub use chorus_providers::extract::cookies::{CookieError, MOST_BYTES, Uploaded};

use super::Discover;
use crate::budget;

impl Discover {
    /// The uploaded cookies: since when, and whether YouTube still accepts them.
    pub fn youtube_cookies(&self) -> Option<Uploaded> {
        self.extractor()?.cookies().state()
    }

    /// Keep these cookies in place of any there were. What YouTube refuses plays with them from the next song on.
    pub async fn upload_youtube_cookies(&self, file: Secret<String>) -> Result<(), CookieError> {
        let folder = self.extractor().ok_or(CookieError::NoExtractor)?.cookies();
        on_disk(move || folder.put(&file)).await?;
        if let Some(b) = budget::shared() {
            b.other_cookies();
        }
        // The songs another service plays meanwhile are asked of YouTube again.
        self.inner.stand_ins.forget_all();
        tracing::info!("YouTube cookies were uploaded");
        Ok(())
    }

    pub async fn remove_youtube_cookies(&self) -> Result<(), CookieError> {
        let folder = self.extractor().ok_or(CookieError::NoExtractor)?.cookies();
        on_disk(move || folder.remove()).await?;
        tracing::info!("the YouTube cookies were removed");
        Ok(())
    }
}

async fn on_disk(work: impl FnOnce() -> Result<(), CookieError> + Send + 'static) -> Result<(), CookieError> {
    tokio::task::spawn_blocking(work).await.map_err(|e| CookieError::Disk(std::io::Error::other(e)))?
}
