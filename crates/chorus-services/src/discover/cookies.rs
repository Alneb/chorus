//! The YouTube cookies an administrator may upload (DISCOVERY.md §4). The content only passes through here.

use chorus_domain::secret::Secret;
use chorus_domain::stream::VideoId;
pub use chorus_providers::extract::cookies::{CookieError, MOST_BYTES, Uploaded};
use chorus_providers::extract::protocol::TryCookies;

use super::Discover;
use crate::budget::{self, Session, What, Who};

/// The song uploaded cookies are tried with: the updater's own, public for many years.
const TRIED_WITH: &str = "4IJI6soiQhI";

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
        self.try_youtube_cookies().await;
        Ok(())
    }

    /// Ask YouTube for one song with them now, so that whoever uploaded them hears it if they don't work: the
    /// first song that needed them came 19 hours later (2026-12-26). How it went is counted beside them.
    async fn try_youtube_cookies(&self) {
        let (Some(x), Ok(video_id)) = (self.extractor(), VideoId::parse(TRIED_WITH)) else { return };
        if let Some(b) = budget::shared()
            && b.turn(Who::Person, What::Play, Session::Account).await.is_err()
        {
            return;
        }
        match x.ask(&TryCookies { video_id }).await {
            Ok(a) => tracing::info!(works = a.value.works, "the uploaded YouTube cookies were tried"),
            Err(e) => tracing::warn!("the uploaded YouTube cookies couldn't be tried: {e}"),
        }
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
