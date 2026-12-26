//! The YouTube cookies an administrator may upload (DISCOVERY.md §4). The content only passes through here.

use chorus_domain::secret::Secret;
use chorus_domain::stream::VideoId;
use chorus_domain::time::UnixMs;
pub use chorus_providers::extract::cookies::{CookieError, MOST_BYTES, Uploaded};
use chorus_providers::extract::protocol::TryCookies;

use super::Discover;
use crate::budget::{self, Session, What, Who};

/// The song uploaded cookies are tried with: the updater's own, public for many years.
const TRIED_WITH: &str = "4IJI6soiQhI";
/// Unused for this long, they are used once: YouTube renews cookies only as they are used (owner, 2026-12-26).
const IDLE_MS: i64 = 6 * 3600 * 1000;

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
        self.try_youtube_cookies(Who::Person).await;
        Ok(())
    }

    /// Use cookies that lie idle, so that YouTube renews them. Those it signed out are left alone.
    pub async fn keep_youtube_cookies(&self, now: UnixMs) {
        if self.youtube_cookies().is_some_and(|c| is_idle(&c, now)) {
            self.try_youtube_cookies(Who::Itself).await;
        }
    }

    /// Ask YouTube for one song with them now, so that whoever uploaded them hears it if they don't work: the
    /// first song that needed them came 19 hours later (2026-12-26). How it went is counted beside them.
    async fn try_youtube_cookies(&self, who: Who) {
        let (Some(x), Ok(video_id)) = (self.extractor(), VideoId::parse(TRIED_WITH)) else { return };
        if let Some(b) = budget::shared()
            && b.turn(who, What::Play, Session::Account).await.is_err()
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

fn is_idle(cookies: &Uploaded, now: UnixMs) -> bool {
    let used = cookies.uses.last_used_at.unwrap_or(cookies.at);
    cookies.accepted && now.0 - used.0 >= IDLE_MS
}

async fn on_disk(work: impl FnOnce() -> Result<(), CookieError> + Send + 'static) -> Result<(), CookieError> {
    tokio::task::spawn_blocking(work).await.map_err(|e| CookieError::Disk(std::io::Error::other(e)))?
}

#[cfg(test)]
mod tests {
    use chorus_providers::extract::cookies::Uses;

    use super::*;

    #[test]
    fn only_cookies_that_lie_idle_and_still_work_are_used_to_keep_them() {
        let uses = |at| Uses { last_used_at: Some(UnixMs(at)), ..Uses::default() };
        let fresh = Uploaded { at: UnixMs(0), accepted: true, everyday: false, uses: Uses::default() };
        assert!(!is_idle(&fresh, UnixMs(IDLE_MS - 1)));
        assert!(is_idle(&fresh, UnixMs(IDLE_MS)));
        let in_use = Uploaded { uses: uses(IDLE_MS), ..fresh.clone() };
        assert!(!is_idle(&in_use, UnixMs(IDLE_MS + 1)));
        let ended = Uploaded { accepted: false, ..fresh };
        assert!(!is_idle(&ended, UnixMs(IDLE_MS * 9)));
    }
}
