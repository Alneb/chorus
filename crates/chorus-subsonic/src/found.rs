//! Songs of the streaming providers [G-179] (chorus-services `discover::beyond`): they follow the
//! library's own in `search3`, `search2` and `search`.
//!
//! A song that was only shown has no row: its id names the stream ([`ids::stream`]). A method that uses the
//! song ([`crate::Method::uses_songs`]) gives it one first ([`place`]), and then runs as for any other song.

use std::path::PathBuf;

use chorus_domain::scope::Scope;
use chorus_domain::stream::StreamRef;
use chorus_services::discover::beyond::{Beyond, FoundSong, Typed};
use chorus_services::discover::cover::fetch_found;
use chorus_services::model::{DeviceRow, Personal};
use chorus_services::scrobble::now;
use tracing::{debug, warn};

use crate::payload::{self, Child};
use crate::response::SubsonicError;
use crate::{Params, SubsonicState, ids, internal};

/// The parameters that name songs.
const NAMES_SONGS: [&str; 5] = ["id", "mediaId", "songId", "songIdToAdd", "current"];

/// The songs a search asks for.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub count: u32,
    pub offset: u32,
}

/// The library's songs for the words, then the providers' while the page has room. They follow the first page
/// only: an app that pages on reads the library to its end.
pub async fn songs(
    app: &SubsonicState,
    words: &str,
    page: Page,
    st: &Personal,
    device: Option<&DeviceRow>,
) -> Result<Vec<Child>, SubsonicError> {
    let mine = app.search.tracks(words, page.count, page.offset).await.map_err(|e| internal(&e))?;
    let mut out = payload::songs(&mine, st);
    if let Some(d) = device.filter(|d| page.offset == 0 && d.allows(Scope::Stream)) {
        let typed = Typed { device: d.id, words, room: (page.count as usize).saturating_sub(mine.len()) };
        let more = app.svc().library().beyond(&app.discover, &app.search, typed, &mine).await;
        out.extend(more.iter().map(|b| match b {
            Beyond::Here(row) => payload::child(row, st),
            Beyond::Found(song) => payload::found(song),
        }));
    }
    Ok(out)
}

/// Give the found songs a request names their rows. One that can't have one is left to the method, which then
/// finds no such song.
pub async fn place(app: &SubsonicState, p: &Params, device: &DeviceRow) {
    if !device.allows(Scope::Stream) {
        return;
    }
    let named: Vec<StreamRef> = NAMES_SONGS.iter().flat_map(|k| p.all(k)).filter_map(ids::stream_of).collect();
    for stream in named {
        let (library, key) = (app.svc().library(), &app.auth.key);
        if let Err(e) = library.place_shown(&app.discover, key, &app.art, &stream, now()).await {
            warn!(%stream, error = %e, "a found song can't be used");
        }
    }
}

/// The song an id names, as a search showed it lately.
pub fn shown(app: &SubsonicState, raw: &str) -> Option<FoundSong> {
    app.discover.shown(&ids::stream_of(raw)?)
}

/// The provider's picture of a song a search showed lately.
pub async fn picture(app: &SubsonicState, raw: &str, size: Option<u32>) -> Option<PathBuf> {
    let picture = shown(app, raw)?.picture?;
    fetch_found(&app.art, None, &picture, size).await.unwrap_or_else(|e| {
        debug!(error = %e, "a found song's picture can't be had");
        None
    })
}
