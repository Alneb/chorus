//! ListenBrainz's statistics (`/1/stats/user/{user}/…`) of the caller's own listens: most played
//! artists, releases, albums and recordings, and how many listens at each time. The counting is the native
//! API's (`/api/listens/…`): only listens linked to a song have an artist or an album to count for.
//!
//! LB counts in batches and answers 204 until it has; chorus counts when asked, so a time without
//! listens is a 200 with empty lists (some clients read a body whatever the status is).

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chorus_domain::id::{ReleaseGroupId, UserId};
use chorus_domain::time::UnixMs;
use chorus_services::error::ServiceError;
use chorus_services::model::{AlbumIds, AlbumRow, ArtistRow, Heard, HeardOrder, HeardQuery, StatsQuery, TrackRow};
use chorus_services::scrobble::now;
use chrono::{DateTime, Datelike, Days, Months, NaiveDate};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tracing::warn;

use crate::listenbrainz::{DEFAULT_COUNT, LbError, MAX_COUNT, Own, number};
use crate::{LbState, to_secs};

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new()
        .route("/1/stats/user/{user}/artists", get(artists))
        .route("/1/stats/user/{user}/releases", get(releases))
        .route("/1/stats/user/{user}/release-groups", get(release_groups))
        .route("/1/stats/user/{user}/recordings", get(recordings))
        .route("/1/stats/user/{user}/listening-activity", get(listening_activity))
}

/// LB's `ALLOWED_STATISTICS_RANGE`. One without `this_` is the last complete one, in UTC as LB's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Range {
    ThisWeek,
    ThisMonth,
    ThisYear,
    Week,
    Month,
    Quarter,
    HalfYearly,
    Year,
    AllTime,
}

/// The first day of a time and the first after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    from: NaiveDate,
    to: NaiveDate,
}

/// What one bar of the listening activity stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bar {
    Day,
    Month,
    Year,
}

impl Range {
    pub(crate) fn parse(s: Option<&str>) -> Result<Self, LbError> {
        Ok(match s.unwrap_or("all_time") {
            "this_week" => Self::ThisWeek,
            "this_month" => Self::ThisMonth,
            "this_year" => Self::ThisYear,
            "week" => Self::Week,
            "month" => Self::Month,
            "quarter" => Self::Quarter,
            "half_yearly" => Self::HalfYearly,
            "year" => Self::Year,
            "all_time" => Self::AllTime,
            other => return Err(LbError::bad(format!("Invalid range: {other}"))),
        })
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ThisWeek => "this_week",
            Self::ThisMonth => "this_month",
            Self::ThisYear => "this_year",
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::HalfYearly => "half_yearly",
            Self::Year => "year",
            Self::AllTime => "all_time",
        }
    }

    /// The time it stands for on `today`, and the one of the same kind before it; `None`: all time
    /// (or a date no calendar has).
    fn spans(self, today: NaiveDate) -> Option<(Span, Span)> {
        let month = today.with_day(1)?;
        let back = |from: NaiveDate, months| from.checked_sub_months(Months::new(months));
        let on = |from: NaiveDate, months| from.checked_add_months(Months::new(months));
        // The first day of the running week, month, quarter, half or year, and its length.
        let (start, months) = match self {
            Self::ThisWeek | Self::Week => {
                let monday = today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()))?;
                let first = if self == Self::Week { monday.checked_sub_days(Days::new(7))? } else { monday };
                let (before, after) = (first.checked_sub_days(Days::new(7))?, first.checked_add_days(Days::new(7))?);
                return Some((Span { from: first, to: after }, Span { from: before, to: first }));
            }
            Self::ThisMonth | Self::Month => (month, 1),
            Self::Quarter => (back(month, today.month0() % 3)?, 3),
            Self::HalfYearly => (back(month, today.month0() % 6)?, 6),
            Self::ThisYear | Self::Year => (month.with_month(1)?, 12),
            Self::AllTime => return None,
        };
        let running = matches!(self, Self::ThisMonth | Self::ThisYear);
        let from = if running { start } else { back(start, months)? };
        Some((Span { from, to: on(from, months)? }, Span { from: back(from, months)?, to: from }))
    }

    const fn bar(self) -> Bar {
        match self {
            Self::AllTime => Bar::Year,
            Self::ThisYear | Self::HalfYearly | Self::Year => Bar::Month,
            Self::ThisWeek | Self::ThisMonth | Self::Week | Self::Month | Self::Quarter => Bar::Day,
        }
    }
}

/// Midnight in UTC.
pub(crate) fn midnight(day: NaiveDate) -> UnixMs {
    UnixMs(day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis())
}

/// The first and the last moment that count of a range.
pub(crate) fn times(range: Range, now: UnixMs) -> Result<(UnixMs, UnixMs), LbError> {
    let Some((span, _)) = spans(range, now)? else { return Ok((UnixMs(0), now)) };
    Ok((midnight(span.from), last_of(span, now)))
}

fn last_of(span: Span, now: UnixMs) -> UnixMs {
    UnixMs((midnight(span.to).0 - 1).min(now.0))
}

fn spans(range: Range, now: UnixMs) -> Result<Option<(Span, Span)>, LbError> {
    let today = DateTime::from_timestamp_millis(now.0).ok_or_else(LbError::internal)?.date_naive();
    Ok(range.spans(today))
}

pub(crate) fn failed(e: &ServiceError) -> LbError {
    warn!(error = %e, "reading ListenBrainz statistics failed");
    LbError::internal()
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
async fn artists(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ChartQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let chart = state.svc().per_user().heard_artists(d.user.id, asked.query()).await.map_err(|e| failed(&e))?;
    let page = asked.page(&chart);
    let items = artist_items(&state, page).await?;
    Ok(asked.answer(&d.user.name, ("artists", "total_artist_count"), &items, chart.len()))
}

/// `GET /1/stats/user/{user}/releases`.
async fn releases(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ChartQuery>,
) -> Result<Response, LbError> {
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
async fn recordings(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ChartQuery>,
) -> Result<Response, LbError> {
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
async fn release_groups(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ChartQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let editions = state.svc().per_user().heard_albums(d.user.id, asked.query()).await.map_err(|e| failed(&e))?;
    let chart = group_items(&state, &editions).await?;
    let of = ("release_groups", "total_release_group_count");
    Ok(asked.answer(&d.user.name, of, asked.page(&chart), chart.len()))
}

#[derive(Debug, Deserialize)]
pub(crate) struct ActivityQuery {
    pub(crate) range: Option<String>,
}

/// `GET /1/stats/user/{user}/listening-activity`: the time asked for and, as LB does, the one before
/// it; for all time each year with a listen.
async fn listening_activity(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ActivityQuery>,
) -> Result<Response, LbError> {
    let range = Range::parse(q.range.as_deref())?;
    let now = now();
    let (_, until) = times(range, now)?;
    let mut counted = Vec::new();
    let from = match spans(range, now)? {
        // Each on its own: both quarters together would be counted by month.
        Some((span, before)) if range.bar() == Bar::Day => {
            for part in [before, span] {
                counted.extend(told(&state, d.user.id, Some(midnight(part.from)), last_of(part, now)).await?);
            }
            midnight(before.from)
        }
        Some((_, before)) => {
            counted = told(&state, d.user.id, Some(midnight(before.from)), until).await?;
            midnight(before.from)
        }
        None => {
            counted = told(&state, d.user.id, None, until).await?;
            UnixMs(0)
        }
    };
    let bars: Vec<Value> = bars(&counted, range.bar())
        .into_iter()
        .filter(|(_, listens)| range != Range::AllTime || *listens > 0)
        .filter_map(|(first, listens)| {
            let (next, name) = match range.bar() {
                Bar::Day => (first.checked_add_days(Days::new(1))?, first.format("%A %d %B %Y")),
                Bar::Month => (first.checked_add_months(Months::new(1))?, first.format("%B %Y")),
                Bar::Year => (first.checked_add_months(Months::new(12))?, first.format("%Y")),
            };
            Some(bar_item(first, next, &name.to_string(), listens))
        })
        .collect();
    let body = json!({ "payload": {
        "listening_activity": bars,
        "range": range.as_str(),
        "from_ts": to_secs(from),
        "to_ts": to_secs(until),
        "last_updated": to_secs(now),
        "user_id": d.user.name,
    } });
    Ok(axum::Json(body).into_response())
}

/// One bar of a time, from `first` until the day before `next`.
pub(crate) fn bar_item(first: NaiveDate, next: NaiveDate, name: &str, listens: u32) -> Value {
    json!({
        "from_ts": to_secs(midnight(first)),
        "to_ts": to_secs(midnight(next)) - 1,
        "time_range": name,
        "listen_count": listens,
    })
}

/// The listens of each day or month (whichever the statistics tell of so long a time), silent ones too.
pub(crate) async fn told(
    state: &LbState,
    user: UserId,
    since: Option<UnixMs>,
    until: UnixMs,
) -> Result<Vec<(NaiveDate, u32)>, LbError> {
    let q = StatsQuery { since, until, utc_offset_minutes: 0 };
    let stats = state.svc().per_user().listen_stats(user, q).await.map_err(|e| failed(&e))?;
    let points = stats.over_time.into_iter();
    Ok(points.filter_map(|p| Some((p.start.parse().ok()?, p.listens))).collect())
}

/// Days or months added up to longer bars, each by its first day.
fn bars(counted: &[(NaiveDate, u32)], bar: Bar) -> Vec<(NaiveDate, u32)> {
    let first = |day: NaiveDate| match bar {
        Bar::Day => Some(day),
        Bar::Month => day.with_day(1),
        Bar::Year => day.with_day(1)?.with_month(1),
    };
    let mut out: Vec<(NaiveDate, u32)> = Vec::new();
    for (day, listens) in counted {
        let Some(start) = first(*day) else { continue };
        match out.last_mut() {
            Some((same, sum)) if *same == start => *sum = sum.saturating_add(*listens),
            _ => out.push((start, *listens)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn a_range_is_the_running_time_or_the_last_complete_one() {
        // A Thursday.
        let told = |range: &str| {
            let (span, before) = Range::parse(Some(range)).unwrap().spans(day("2026-05-14")).unwrap();
            assert_eq!(before.to, span.from, "{range}");
            (before.from.to_string(), span.from.to_string(), span.to.to_string())
        };
        let is = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
        assert_eq!(told("this_week"), is("2026-05-04", "2026-05-11", "2026-05-18"));
        assert_eq!(told("week"), is("2026-04-27", "2026-05-04", "2026-05-11"));
        assert_eq!(told("this_month"), is("2026-04-01", "2026-05-01", "2026-06-01"));
        assert_eq!(told("month"), is("2026-03-01", "2026-04-01", "2026-05-01"));
        assert_eq!(told("quarter"), is("2025-10-01", "2026-01-01", "2026-04-01"));
        assert_eq!(told("half_yearly"), is("2025-01-01", "2025-07-01", "2026-01-01"));
        assert_eq!(told("this_year"), is("2025-01-01", "2026-01-01", "2027-01-01"));
        assert_eq!(told("year"), is("2024-01-01", "2025-01-01", "2026-01-01"));
        assert_eq!(Range::parse(None).unwrap().spans(day("2026-05-14")), None);
        assert!(Range::parse(Some("fortnight")).is_err());
    }

    #[test]
    fn months_add_up_to_years() {
        let months = [(day("2024-11-01"), 2), (day("2024-12-01"), 3), (day("2025-01-01"), 4)];
        assert_eq!(bars(&months, Bar::Year), [(day("2024-01-01"), 5), (day("2025-01-01"), 4)]);
        assert_eq!(bars(&months, Bar::Day), months);
    }
}
