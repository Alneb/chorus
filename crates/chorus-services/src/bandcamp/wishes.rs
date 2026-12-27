//! What somebody wishes for at Bandcamp, and what those they follow there put out, read when it is looked at. It is
//! kept for a while: a long list takes many questions.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::{ReleaseUid, UserId};
use chorus_domain::stream::{BandcampItemUrl, ProviderId};
use chorus_providers::bandcamp_buys::Wished;
use tracing::warn;

use super::{BandcampError, Purchases};
use crate::discover::cover::Picture;
use crate::services::Services;

/// So long a list is taken as it was.
const FRESH: Duration = Duration::from_secs(30 * 60);

pub(super) type Kept = Mutex<HashMap<UserId, (Instant, Arc<Read>)>>;

#[derive(Debug, Default)]
pub(super) struct Read {
    wished: Vec<Wished>,
    news: Vec<Wished>,
}

/// Both lists.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    /// The last wish first.
    pub wishes: Vec<Wish>,
    /// Releases of the artists and labels they follow there, the last first, without what is here.
    pub news: Vec<Wish>,
}

/// Something on the wishlist, and the album here that it is.
#[derive(Debug, Clone)]
pub struct Wish {
    pub url: String,
    pub artist: String,
    pub title: String,
    /// A song alone, no album.
    pub song: bool,
    pub picture: Option<Picture>,
    pub ours: Option<ReleaseUid>,
}

impl Purchases {
    /// The page there of an album here, if it has one.
    pub async fn page_of(&self, album: ReleaseUid) -> Result<Option<BandcampItemUrl>, BandcampError> {
        Ok(self.0.store.bandcamp_page_of_album(album).await?)
    }

    /// The lists of `user`; empty without an account.
    pub async fn lists(&self, user: UserId) -> Result<Lists, BandcampError> {
        let read = self.read_lists(user).await?;
        let mut news = self.told(&read.news).await?;
        news.retain(|n| n.ours.is_none());
        Ok(Lists { wishes: self.told(&read.wished).await?, news })
    }

    async fn told(&self, all: &[Wished]) -> Result<Vec<Wish>, BandcampError> {
        let mut out = Vec::with_capacity(all.len());
        for w in all {
            let url = w.at.as_str().to_owned();
            let song = url.contains("/track/");
            let ours =
                if song { None } else { Services::new(&self.0.store).wanted().ours(&w.artist, &w.title).await? };
            let picture = w.cover.clone().map(|address| Picture::Provider { from: ProviderId::Bandcamp, address });
            out.push(Wish { url, artist: w.artist.clone(), title: w.title.clone(), song, picture, ours });
        }
        Ok(out)
    }

    /// The reading goes on when whoever asked gives up: a long list takes longer than an app waits, and the next look
    /// finds it.
    async fn read_lists(&self, user: UserId) -> Result<Arc<Read>, BandcampError> {
        let here = self.clone();
        let read = tokio::spawn(async move { here.read_in_turn(user).await }).await;
        read.unwrap_or_else(|e| Err(BandcampError::Away(e.to_string())))
    }

    async fn read_in_turn(&self, user: UserId) -> Result<Arc<Read>, BandcampError> {
        let _one = self.0.reading.take(&user.raw().to_string()).await;
        let Some(account) = self.0.store.bandcamp_account(user).await? else {
            self.forget_lists(user);
            return Ok(Arc::default());
        };
        if let Some((at, lists)) = self.0.lists.lock().unwrap_or_else(PoisonError::into_inner).get(&user)
            && at.elapsed() < FRESH
        {
            return Ok(lists.clone());
        }
        let session = self.session(&account)?;
        let fan = self.0.shop.who(&session).await?;
        let wished = self.0.shop.wished(&session, &fan).await?;
        // The wishlist is worth showing without the news.
        let news = self.0.shop.news(&session, &fan).await.unwrap_or_else(|e| {
            warn!(stage = "bandcamp", user = user.raw(), "the new releases can't be read: {}", e.message);
            Vec::new()
        });
        let lists = Arc::new(Read { wished, news });
        // Another account was connected meanwhile, or none is: its lists aren't these.
        if self.0.store.bandcamp_account(user).await?.is_none_or(|a| a.fan != account.fan) {
            return Ok(lists);
        }
        let mut kept = self.0.lists.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(user, (Instant::now(), lists.clone()));
        Ok(lists)
    }

    /// The next look reads them anew.
    pub(super) fn forget_lists(&self, user: UserId) {
        self.0.lists.lock().unwrap_or_else(PoisonError::into_inner).remove(&user);
    }
}
