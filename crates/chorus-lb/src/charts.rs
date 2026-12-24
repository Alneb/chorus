//! ListenBrainz's statistics (`/1/stats/user/{user}/…`) of the caller's own listens: most played
//! artists, releases, albums and recordings. The counting is the native
//! API's (`/api/listens/…`): only listens linked to a song have an artist or an album to count for.
//!
//! LB counts in batches and answers 204 until it has; chorus counts when asked, so a time without
//! listens is a 200 with empty lists (some clients read a body whatever the status is).

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chorus_domain::id::ReleaseGroupId;
use chorus_domain::time::UnixMs;
use chorus_services::model::{AlbumIds, AlbumRow, ArtistRow, Heard, HeardOrder, HeardQuery, TrackRow};
use chorus_services::scrobble::now;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::listenbrainz::{Ask, DEFAULT_COUNT, LbError, MAX_COUNT, failed, number};
use crate::times::{Range, times};
use crate::{LbState, to_secs};

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new()
        .route("/1/stats/user/{user}/artists", get(artists))
        .route("/1/stats/user/{user}/releases", get(releases))
        .route("/1/stats/user/{user}/release-groups", get(release_groups))
        .route("/1/stats/user/{user}/recordings", get(recordings))
}

#[derive(Debug, Deserialize)]
struct ChartQuery {
    range: Option<String>,
    count: Option<String>,
    offset: Option<String>,
}

/// One chart as asked for.
#[derive(Debug, Clone, Copy)]
struct Asked {
    range: Range,
    from: UnixMs,
    until: UnixMs,
    count: usize,
    offset: usize,
}

impl Asked {
    fn read(q: &ChartQuery) -> Result<Self, LbError> {
        let range = Range::parse(q.range.as_deref())?;
        let (from, until) = times(range, now())?;
        let count = number(q.count.as_deref(), "count")?.unwrap_or(i64::from(DEFAULT_COUNT));
        let offset = number(q.offset.as_deref(), "offset")?.unwrap_or(0);
        Ok(Self {
            range,
            from,
            until,
            count: usize::try_from(count.clamp(0, i64::from(MAX_COUNT))).unwrap_or(0),
            offset: usize::try_from(offset.max(0)).unwrap_or(usize::MAX),
        })
    }

    /// The whole chart, as long as LB makes one: the total an answer names is its length.
    const fn query(&self) -> HeardQuery {
        HeardQuery {
            order: HeardOrder::Most,
            since: self.from,
            until: self.until,
            owned: None,
            limit: MAX_COUNT,
            offset: 0,
        }
    }

    fn page<'a, T>(&self, chart: &'a [T]) -> &'a [T] {
        let rest = chart.get(self.offset..).unwrap_or_default();
        rest.get(..self.count).unwrap_or(rest)
    }

    /// `list` and `total` are LB's names for what is in it and how many there are.
    fn answer(&self, user: &str, (list, total): (&str, &str), items: &[Value], all: usize) -> Response {
        let mut payload = Map::new();
        payload.insert(list.to_owned(), json!(items));
        payload.insert(total.to_owned(), json!(all));
        payload.insert("count".to_owned(), json!(items.len()));
        payload.insert("offset".to_owned(), json!(self.offset));
        payload.insert("range".to_owned(), json!(self.range.as_str()));
        payload.insert("from_ts".to_owned(), json!(to_secs(self.from)));
        payload.insert("to_ts".to_owned(), json!(to_secs(self.until)));
        payload.insert("last_updated".to_owned(), json!(to_secs(now())));
        payload.insert("user_id".to_owned(), json!(user));
        axum::Json(json!({ "payload": payload })).into_response()
    }
}

/// `GET /1/stats/user/{user}/artists`: everybody a song credits counts.
async fn artists(Ask { state, d, q, .. }: Ask<ChartQuery>) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let chart = state.svc().per_user().heard_artists(d.user.id, asked.query()).await.map_err(|e| failed(&e))?;
    let page = asked.page(&chart);
    let items = artist_items(&state, page).await?;
    Ok(asked.answer(&d.user.name, ("artists", "total_artist_count"), &items, chart.len()))
}

/// `GET /1/stats/user/{user}/releases`.
async fn releases(Ask { state, d, q, .. }: Ask<ChartQuery>) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let chart = state.svc().per_user().heard_albums(d.user.id, asked.query()).await.map_err(|e| failed(&e))?;
    let page = asked.page(&chart);
    let ids: Vec<_> = page.iter().map(|h| h.item.id).collect();
    let known = state.svc().ids().album_ids(&ids).await.map_err(|e| failed(&e))?;
    let items: Vec<Value> = page
        .iter()
        .map(|h| {
            let ids = known.get(&h.item.id).cloned().unwrap_or_default();
            json!({
                "artist_name": h.item.artist,
                "artist_mbids": ids.artists.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "release_name": h.item.name,
                "release_mbid": ids.release.map(|m| m.to_string()),
                "listen_count": h.plays,
            })
        })
        .collect();
    Ok(asked.answer(&d.user.name, ("releases", "total_release_count"), &items, chart.len()))
}

/// `GET /1/stats/user/{user}/recordings`.
async fn recordings(Ask { state, d, q, .. }: Ask<ChartQuery>) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let chart = state.svc().per_user().heard_songs(d.user.id, asked.query()).await.map_err(|e| failed(&e))?;
    let page = asked.page(&chart);
    let items = song_items(&state, page).await?;
    Ok(asked.answer(&d.user.name, ("recordings", "total_recording_count"), &items, chart.len()))
}

/// `chart` as LB lists artists.
pub(crate) async fn artist_items(state: &LbState, chart: &[Heard<ArtistRow>]) -> Result<Vec<Value>, LbError> {
    let ids: Vec<_> = chart.iter().map(|h| h.item.id).collect();
    let known = state.svc().ids().artist_ids(&ids).await.map_err(|e| failed(&e))?;
    let item = |h: &Heard<ArtistRow>| {
        let mbid = known.get(&h.item.id).map(ToString::to_string);
        json!({
            "artist_name": h.item.name,
            "artist_mbid": mbid,
            "artist_mbids": mbid.iter().collect::<Vec<_>>(),
            "listen_count": h.plays,
        })
    };
    Ok(chart.iter().map(item).collect())
}

/// `chart` as LB lists recordings.
pub(crate) async fn song_items(state: &LbState, chart: &[Heard<TrackRow>]) -> Result<Vec<Value>, LbError> {
    let ids: Vec<_> = chart.iter().map(|h| h.item.recording).collect();
    let known = state.svc().ids().song_ids(&ids).await.map_err(|e| failed(&e))?;
    let item = |h: &Heard<TrackRow>| {
        let ids = known.get(&h.item.recording).cloned().unwrap_or_default();
        json!({
            "artist_name": h.item.artist,
            "artist_mbids": ids.artists.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "track_name": h.item.title,
            "recording_mbid": ids.recording.map(|m| m.to_string()),
            "release_name": h.item.album,
            "release_mbid": ids.release(Some(&h.item.album)).map(|r| r.mbid.to_string()),
            "listen_count": h.plays,
        })
    };
    Ok(chart.iter().map(item).collect())
}

/// A chart of editions as LB lists release groups: those of one album together, the most played first.
pub(crate) async fn group_items(state: &LbState, chart: &[Heard<AlbumRow>]) -> Result<Vec<Value>, LbError> {
    let ids: Vec<_> = chart.iter().map(|h| h.item.id).collect();
    let known = state.svc().ids().album_ids(&ids).await.map_err(|e| failed(&e))?;
    let mut at: HashMap<ReleaseGroupId, usize> = HashMap::new();
    let mut groups: Vec<(&Heard<AlbumRow>, AlbumIds, u32)> = Vec::new();
    for h in chart {
        let Some(ids) = known.get(&h.item.id) else { continue };
        let Some(album) = ids.album else { continue };
        match at.get(&album).and_then(|i| groups.get_mut(*i)) {
            Some((_, _, plays)) => *plays = plays.saturating_add(h.plays),
            None => {
                at.insert(album, groups.len());
                groups.push((h, ids.clone(), h.plays));
            }
        }
    }
    groups.sort_by_key(|(_, _, plays)| std::cmp::Reverse(*plays));
    let item = |(h, ids, plays): (&Heard<AlbumRow>, AlbumIds, u32)| {
        json!({
            "artist_name": h.item.artist,
            "artist_mbids": ids.artists.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "release_group_name": h.item.name,
            "release_group_mbid": ids.group.map(|m| m.to_string()),
            "listen_count": plays,
        })
    };
    Ok(groups.into_iter().map(item).collect())
}

/// `GET /1/stats/user/{user}/release-groups`: albums, whatever the edition played.
async fn release_groups(Ask { state, d, q, .. }: Ask<ChartQuery>) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let editions = state.svc().per_user().heard_albums(d.user.id, asked.query()).await.map_err(|e| failed(&e))?;
    let chart = group_items(&state, &editions).await?;
    let of = ("release_groups", "total_release_group_count");
    Ok(asked.answer(&d.user.name, of, asked.page(&chart), chart.len()))
}
