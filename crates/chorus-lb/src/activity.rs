//! More of ListenBrainz's statistics of the caller's own listens: by hour, by the year the music is
//! from, by genre and by artist, and a year told back. Times are UTC, as LB's.
//!
//! What chorus doesn't know is left out, never made up: where artists are from (`artist-map` answers
//! LB's 204), and in the year's payload the map, similar people and the playlists LB makes.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chorus_domain::id::{ArtistId, ReleaseGroupId, UserId};
use chorus_domain::time::UnixMs;
use chorus_services::model::{
    ArtistInStep, ArtistRow, GenreAtHour, Heard, HeardOrder, HeardQuery, HourOfWeek, ListenStep, RecapQuery,
};
use chorus_services::scrobble::now;
use chrono::{DateTime, Datelike, Days, Months, NaiveDate};
use serde_json::{Map, Value, json};

use crate::charts::{
    ActivityQuery, Range, artist_items, bar_item, failed, group_items, midnight, song_items, times, told,
};
use crate::listenbrainz::{LbError, Own};
use crate::{LbState, to_secs};

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new()
        .route("/1/stats/user/{user}/daily-activity", get(daily))
        .route("/1/stats/user/{user}/era-activity", get(era))
        .route("/1/stats/user/{user}/genre-activity", get(genres))
        .route("/1/stats/user/{user}/artist-activity", get(artists))
        .route("/1/stats/user/{user}/artist-evolution-activity", get(evolution))
        .route("/1/stats/user/{user}/artist-map", get(artist_map))
        .route("/1/stats/user/{user}/year-in-music", get(last_year))
        .route("/1/stats/user/{user}/year-in-music/{year}", get(year))
}

/// How many of the most played artists the statistics by artist tell of, and of each kind the year's do.
const TOLD: u32 = 50;

/// By `strftime`'s number.
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A time asked for, both ends included.
#[derive(Debug, Clone, Copy)]
struct Asked {
    range: Range,
    from: UnixMs,
    until: UnixMs,
}

impl Asked {
    fn read(q: &ActivityQuery) -> Result<Self, LbError> {
        let range = Range::parse(q.range.as_deref())?;
        let (from, until) = times(range, now())?;
        Ok(Self { range, from, until })
    }

    fn answer(&self, user: &str, name: &str, what: &Value) -> Response {
        let body = json!({ "payload": {
            name: what,
            "range": self.range.as_str(),
            "from_ts": to_secs(self.from),
            "to_ts": to_secs(self.until),
            "last_updated": to_secs(now()),
            "user_id": user,
        } });
        axum::Json(body).into_response()
    }
}

/// The most played, from a time's first moment to its last.
const fn most(from: UnixMs, until: UnixMs, limit: u32) -> HeardQuery {
    HeardQuery { order: HeardOrder::Most, since: from, until, owned: None, limit, offset: 0 }
}

/// `GET /1/stats/user/{user}/daily-activity`: each hour of each day of the week.
async fn daily(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ActivityQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let hours = state.svc().per_user().listens_by_hour(d.user.id, asked.from, asked.until).await;
    Ok(asked.answer(&d.user.name, "daily_activity", &week(&hours.map_err(|e| failed(&e))?)))
}

fn week(heard: &[HourOfWeek]) -> Value {
    let listens = |weekday: usize, hour: u8| {
        let at = heard.iter().find(|h| usize::from(h.weekday) == weekday && h.hour == hour);
        at.map_or(0, |h| h.listens)
    };
    let hours = |weekday: usize| -> Vec<Value> {
        (0..24).map(|hour| json!({ "hour": hour, "listen_count": listens(weekday, hour) })).collect()
    };
    Value::Object(WEEKDAYS.iter().enumerate().map(|(n, name)| ((*name).to_owned(), json!(hours(n)))).collect())
}

/// `GET /1/stats/user/{user}/era-activity`: by the year the music first came out.
async fn era(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ActivityQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let years = state.svc().per_user().listens_by_release_year(d.user.id, asked.from, asked.until).await;
    let years = years.map_err(|e| failed(&e))?;
    let years: Vec<Value> = years.iter().map(|(year, n)| json!({ "year": year, "listen_count": n })).collect();
    Ok(asked.answer(&d.user.name, "era_activity", &json!(years)))
}

/// `GET /1/stats/user/{user}/genre-activity`: LB answers a bare `result` here, not a payload.
async fn genres(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ActivityQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let heard = state.svc().per_user().genres_by_hour(d.user.id, asked.from, asked.until).await;
    let heard = heard.map_err(|e| failed(&e))?;
    Ok(axum::Json(json!({ "result": genre_items(&heard) })).into_response())
}

fn genre_items(heard: &[GenreAtHour]) -> Vec<Value> {
    heard.iter().map(|g| json!({ "genre": g.genre, "hour": g.hour, "listen_count": g.listens })).collect()
}

/// The user's most played artists of a time.
async fn top_artists(
    state: &LbState,
    user: UserId,
    from: UnixMs,
    until: UnixMs,
) -> Result<Vec<Heard<ArtistRow>>, LbError> {
    state.svc().per_user().heard_artists(user, most(from, until, TOLD)).await.map_err(|e| failed(&e))
}

/// `GET /1/stats/user/{user}/artist-activity`: the most played artists, each with the albums heard of them.
async fn artists(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ActivityQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let top = top_artists(&state, d.user.id, asked.from, asked.until).await?;
    let ids: Vec<ArtistId> = top.iter().map(|h| h.item.id).collect();
    let svc = state.svc();
    let heard = svc.per_user().albums_by_artist(d.user.id, asked.from, asked.until, &ids).await;
    let heard = heard.map_err(|e| failed(&e))?;
    let mut releases: Vec<_> = heard.iter().map(|(_, release, _)| *release).collect();
    releases.sort_unstable_by_key(|r| r.raw());
    releases.dedup();
    let known = svc.ids().album_ids(&releases).await.map_err(|e| failed(&e))?;
    let mbids = svc.ids().artist_ids(&ids).await.map_err(|e| failed(&e))?;
    let items: Vec<Value> = top
        .iter()
        .map(|h| {
            // The editions of one album together, the most played first.
            let mut albums: Vec<(ReleaseGroupId, &str, Option<String>, u32)> = Vec::new();
            for (_, release, plays) in heard.iter().filter(|(artist, ..)| *artist == h.item.id) {
                let Some(ids) = known.get(release) else { continue };
                let Some(album) = ids.album else { continue };
                match albums.iter_mut().find(|a| a.0 == album) {
                    Some(a) => a.3 = a.3.saturating_add(*plays),
                    None => albums.push((album, ids.name.as_str(), ids.group.map(|m| m.to_string()), *plays)),
                }
            }
            albums.sort_by_key(|a| std::cmp::Reverse(a.3));
            let albums: Vec<Value> = albums
                .into_iter()
                .map(|(_, name, mbid, n)| json!({ "name": name, "listen_count": n, "release_group_mbid": mbid }))
                .collect();
            json!({
                "name": h.item.name,
                "artist_name": h.item.name,
                "artist_mbid": mbids.get(&h.item.id).map(ToString::to_string),
                "listen_count": h.plays,
                "albums": albums,
            })
        })
        .collect();
    Ok(asked.answer(&d.user.name, "artist_activity", &json!(items)))
}

/// `GET /1/stats/user/{user}/artist-evolution-activity`: the most played artists by day, month or year.
async fn evolution(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<ActivityQuery>,
) -> Result<Response, LbError> {
    let asked = Asked::read(&q)?;
    let step = match asked.range {
        Range::ThisWeek | Range::Week => ListenStep::Weekday,
        Range::ThisMonth | Range::Month => ListenStep::Day,
        Range::ThisYear | Range::Quarter | Range::HalfYearly | Range::Year => ListenStep::Month,
        Range::AllTime => ListenStep::Year,
    };
    let items = evolved(&state, d.user.id, (asked.from, asked.until), step).await?;
    Ok(asked.answer(&d.user.name, "artist_evolution_activity", &json!(items)))
}

/// The name LB gives a step.
fn step_name(step: ListenStep, n: u16) -> String {
    let n = usize::from(n);
    let named = match step {
        ListenStep::Weekday => WEEKDAYS.get(n),
        ListenStep::Month => n.checked_sub(1).and_then(|n| MONTHS.get(n)),
        ListenStep::Day | ListenStep::Year => None,
    };
    named.map_or_else(|| n.to_string(), |name| (*name).to_owned())
}

async fn evolved(
    state: &LbState,
    user: UserId,
    (from, until): (UnixMs, UnixMs),
    step: ListenStep,
) -> Result<Vec<Value>, LbError> {
    let top = top_artists(state, user, from, until).await?;
    let ids: Vec<ArtistId> = top.iter().map(|h| h.item.id).collect();
    let rows = state.svc().per_user().artists_by_step(user, from, until, &ids, step).await.map_err(|e| failed(&e))?;
    let mbids = state.svc().ids().artist_ids(&ids).await.map_err(|e| failed(&e))?;
    let names: HashMap<ArtistId, &str> = top.iter().map(|h| (h.item.id, h.item.name.as_str())).collect();
    let item = |r: &ArtistInStep| {
        json!({
            "time_unit": step_name(step, r.step),
            "artist_mbid": mbids.get(&r.artist).map(ToString::to_string),
            "artist_name": names.get(&r.artist),
            "listen_count": r.listens,
        })
    };
    Ok(rows.iter().map(item).collect())
}

/// `GET /1/stats/user/{user}/artist-map`: chorus doesn't know where artists are from, so it has not
/// been calculated.
async fn artist_map(Own(_): Own, Query(q): Query<ActivityQuery>) -> Result<Response, LbError> {
    Range::parse(q.range.as_deref())?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /1/stats/user/{user}/year-in-music`: the last complete year.
async fn last_year(State(state): State<Arc<LbState>>, Own(d): Own) -> Result<Response, LbError> {
    let today = DateTime::from_timestamp_millis(now().0).ok_or_else(LbError::internal)?;
    told_back(&state, d.user.id, &d.user.name, today.year() - 1).await
}

/// `GET /1/stats/user/{user}/year-in-music/{year}`.
async fn year(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Path((_, year)): Path<(String, String)>,
) -> Result<Response, LbError> {
    let year = year.parse().map_err(|_| LbError::bad(format!("Invalid year: {year}")))?;
    told_back(&state, d.user.id, &d.user.name, year).await
}

async fn told_back(state: &LbState, user: UserId, name: &str, year: i32) -> Result<Response, LbError> {
    let bad = || LbError::bad(format!("Invalid year: {year}"));
    let number = u16::try_from(year).ok().filter(|y| (1970..=9998).contains(y)).ok_or_else(bad)?;
    let first = NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(bad)?;
    let next = first.checked_add_months(Months::new(12)).ok_or_else(bad)?;
    let (from, until) = (midnight(first), UnixMs(midnight(next).0 - 1));
    let mine = state.svc().per_user();
    let recap = RecapQuery { year: number, month: None, utc_offset_minutes: 0, most: TOLD, families: false };
    let recap = mine.recap(user, recap).await.map_err(|e| failed(&e))?;
    if recap.stats.listens == 0 {
        return Err(LbError::none(format!("There are no listens of {year}.")));
    }
    let artists: Vec<Heard<ArtistRow>> = recap.artists.into_iter().map(|a| a.heard).collect();
    let albums = mine.heard_albums(user, most(from, until, u32::MAX)).await.map_err(|e| failed(&e))?;
    let albums = group_items(state, &albums).await?;
    let hours = mine.listens_by_hour(user, from, until).await.map_err(|e| failed(&e))?;
    let genres = mine.genres_by_hour(user, from, until).await.map_err(|e| failed(&e))?;
    let eras = mine.listens_by_release_year(user, from, until).await.map_err(|e| failed(&e))?;
    let eras: Map<String, Value> = eras.into_iter().map(|(year, n)| (year.to_string(), json!(n))).collect();
    let body = json!({ "payload": { "user_name": name, "year": year, "data": {
        "artist_evolution_activity": evolved(state, user, (from, until), ListenStep::Month).await?,
        "day_of_week": busiest_weekday(&hours),
        "genre_activity": genre_items(&genres),
        "listens_per_day": each_day(state, user, first).await?,
        "most_listened_year": eras,
        "top_artists": artist_items(state, &artists).await?,
        "top_genres": top_genres(&genres),
        "top_recordings": song_items(state, &recap.songs).await?,
        "top_release_groups": albums.iter().take(TOLD as usize).collect::<Vec<_>>(),
        "total_artists_count": recap.stats.artists,
        "total_listen_count": recap.stats.listens,
        "total_listening_time": recap.stats.heard_ms / 1000,
        "total_new_artists_discovered": recap.met_in_all,
        "total_recordings_count": recap.stats.songs,
        "total_release_groups_count": albums.len(),
    } } });
    Ok(axum::Json(body).into_response())
}

fn busiest_weekday(hours: &[HourOfWeek]) -> Option<&'static str> {
    let mut days = [0_u32; 7];
    for h in hours {
        if let Some(day) = days.get_mut(usize::from(h.weekday)) {
            *day = day.saturating_add(h.listens);
        }
    }
    let most = days.iter().max().filter(|n| **n > 0)?;
    WEEKDAYS.get(days.iter().position(|n| n == most)?).copied()
}

/// The genres most played, and the share each has of all the genres' plays.
fn top_genres(heard: &[GenreAtHour]) -> Vec<Value> {
    let mut sums: Vec<(&str, u32)> = Vec::new();
    // They come by genre.
    for g in heard {
        match sums.last_mut() {
            Some((name, n)) if *name == g.genre => *n = n.saturating_add(g.listens),
            _ => sums.push((g.genre.as_str(), g.listens)),
        }
    }
    let all: f64 = sums.iter().map(|(_, n)| f64::from(*n)).sum();
    sums.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let share = |n: u32| (f64::from(n) / all * 10_000.0).round() / 100.0;
    sums.iter()
        .take(TOLD as usize)
        .map(|(name, n)| json!({ "genre": name, "genre_count": n, "genre_count_percent": share(*n) }))
        .collect()
}

/// Every day of the year that starts at `first`, the silent ones too. A quarter at a time: the
/// statistics tell of longer times by month.
async fn each_day(state: &LbState, user: UserId, first: NaiveDate) -> Result<Vec<Value>, LbError> {
    let mut days = Vec::with_capacity(366);
    for quarter in 0..4 {
        let on = |months| first.checked_add_months(Months::new(months)).ok_or_else(LbError::internal);
        let (from, next) = (on(quarter * 3)?, on(quarter * 3 + 3)?);
        for (day, listens) in told(state, user, Some(midnight(from)), UnixMs(midnight(next).0 - 1)).await? {
            let Some(after) = day.checked_add_days(Days::new(1)) else { continue };
            days.push(bar_item(day, after, &day.format("%d %B %Y").to_string(), listens));
        }
    }
    Ok(days)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_have_the_names_listenbrainz_gives_them() {
        assert_eq!(step_name(ListenStep::Weekday, 0), "Sunday");
        assert_eq!(step_name(ListenStep::Day, 31), "31");
        assert_eq!(step_name(ListenStep::Month, 9), "September");
        assert_eq!(step_name(ListenStep::Year, 2023), "2023");
    }

    #[test]
    fn genres_add_up_over_the_hours() {
        let at = |genre: &str, hour, listens| GenreAtHour { genre: genre.into(), hour, listens };
        let top = top_genres(&[at("dub", 3, 1), at("folk", 1, 2), at("folk", 9, 1)]);
        assert_eq!(top[0], json!({ "genre": "folk", "genre_count": 3, "genre_count_percent": 75.0 }));
        assert_eq!((top.len(), top_genres(&[]).len()), (2, 0));
    }

    #[test]
    fn a_week_has_every_hour() {
        let hours = [HourOfWeek { weekday: 2, hour: 22, listens: 3 }];
        let week = week(&hours);
        assert_eq!(week["Tuesday"][22], json!({ "hour": 22, "listen_count": 3 }));
        assert_eq!((week["Sunday"].as_array().unwrap().len(), &week["Sunday"][0]["listen_count"]), (24, &json!(0)));
        assert_eq!((busiest_weekday(&hours), busiest_weekday(&[])), (Some("Tuesday"), None));
    }
}
