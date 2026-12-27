//! What somebody wishes for at Bandcamp, read there when it is looked at. It is kept for a while: a long list takes many
//! questions.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::id::{ReleaseUid, UserId};
use chorus_domain::stream::ProviderId;
use chorus_providers::bandcamp_buys::Wished;

use super::{BandcampError, Purchases};
use crate::discover::cover::Picture;
use crate::services::Services;

/// So long a list is taken as it was.
const FRESH: Duration = Duration::from_secs(30 * 60);

pub(super) type Lists = Mutex<HashMap<UserId, (Instant, Arc<Vec<Wished>>)>>;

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
    /// The wishlist of `user`, the last wish first; empty without an account.
    pub async fn wishlist(&self, user: UserId) -> Result<Vec<Wish>, BandcampError> {
        let mut out = Vec::new();
        for w in self.wished(user).await?.iter() {
            let url = w.at.as_str().to_owned();
            let song = url.contains("/track/");
            let ours =
                if song { None } else { Services::new(&self.0.store).wanted().ours(&w.artist, &w.title).await? };
            let picture = w.cover.clone().map(|address| Picture::Provider { from: ProviderId::Bandcamp, address });
            out.push(Wish { url, artist: w.artist.clone(), title: w.title.clone(), song, picture, ours });
        }
        Ok(out)
    }

    async fn wished(&self, user: UserId) -> Result<Arc<Vec<Wished>>, BandcampError> {
        let Some(account) = self.0.store.bandcamp_account(user).await? else {
            self.0.wishes.lock().unwrap_or_else(PoisonError::into_inner).remove(&user);
            return Ok(Arc::default());
        };
        if let Some((at, list)) = self.0.wishes.lock().unwrap_or_else(PoisonError::into_inner).get(&user)
            && at.elapsed() < FRESH
        {
            return Ok(list.clone());
        }
        let session = self.session(&account)?;
        let list = Arc::new(self.0.shop.wished(&session, &self.0.shop.who(&session).await?).await?);
        let mut kept = self.0.wishes.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(user, (Instant::now(), list.clone()));
        Ok(list)
    }
}
