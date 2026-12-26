//! The pages somebody is likely to open next are loaded while they read (docs/design/READ-AHEAD.md): the first artist and
//! albums of a search, the latest albums on an artist's page. Done here, so every app has it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use chorus_domain::id::UserId;
use chorus_domain::stream::RemoteRef;
use chorus_services::discover::RemoteHit;
use chorus_services::whole::{AlbumAt, AlbumCard};
use tokio::task::AbortHandle;

use crate::ApiState;
use crate::whole::{now, whole};

/// Somebody who still types asks again sooner than this; those words are nobody's search.
const SETTLED: Duration = Duration::from_millis(1200);
const ALBUMS: usize = 3;

/// What is being loaded for each person: only what they looked at last.
#[derive(Debug, Default)]
pub struct Ahead(Mutex<HashMap<UserId, AbortHandle>>);

impl Ahead {
    fn instead(&self, user: UserId, now: AbortHandle) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, h| !h.is_finished());
        if let Some(before) = all.insert(user, now) {
            before.abort();
        }
    }
}

fn load(state: &Arc<ApiState>, user: UserId, artists: Vec<String>, albums: Vec<AlbumAt>) {
    if artists.is_empty() && albums.is_empty() {
        return;
    }
    let s = state.clone();
    let task = tokio::spawn(async move {
        tokio::time::sleep(SETTLED).await;
        whole(&s).load_ahead(&artists, &albums, now()).await;
    });
    state.ahead.instead(user, task.abort_handle());
}

/// The first artist and albums of a search, in the order they are shown.
pub(crate) fn of_search<'a>(state: &Arc<ApiState>, user: UserId, shown: impl Iterator<Item = &'a RemoteHit>) {
    let (mut artists, mut albums) = (Vec::new(), Vec::new());
    for hit in shown {
        match &hit.target {
            RemoteRef::Artist(_) if artists.is_empty() => artists.push(hit.title.clone()),
            RemoteRef::Album(at) if albums.len() < ALBUMS => albums.push(AlbumAt::Provider(at.clone())),
            _ => {}
        }
    }
    load(state, user, artists, albums);
}

/// The first albums on an artist's page that aren't here.
pub(crate) fn of_artist(state: &Arc<ApiState>, user: UserId, albums: &[AlbumCard]) {
    let away = albums.iter().filter(|a| a.ours.is_none()).take(ALBUMS).map(|a| a.at.clone());
    load(state, user, Vec::new(), away.collect());
}
