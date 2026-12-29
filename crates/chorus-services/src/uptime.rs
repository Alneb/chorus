//! Which outside services work (`GET /api/services`), from the answers they gave anyway: nothing is asked only to see
//! whether it answers, as YouTube counts every question.

use std::collections::BTreeMap;

use chorus_domain::time::UnixMs;
use chorus_providers::health::{self, Health, Hours};
use chorus_store::ServiceHour;
use chorus_wire::uptime::{Answers, ServicePurpose, ServiceUptime, UptimeDetail, UptimeState};

use crate::error::Result;
use crate::services::{area, write};

const HOUR_MS: i64 = 3_600_000;
const DAY: i64 = 24;
const WEEK: i64 = 7 * DAY;
/// Hours are kept for so long.
const KEPT: i64 = 30 * DAY;
/// How things stand now is told from the hours since then, or from the last one before.
const NOW: i64 = 2;

area! {
    /// How the outside services answer.
    Uptime, uptime
}

/// What a service is for. `None`: a part of another one, not listed.
fn purpose(name: &str) -> Option<ServicePurpose> {
    Some(match name {
        "YouTube" | "YouTube Music" | "Bandcamp" | "SoundCloud" | "SponsorBlock" => ServicePurpose::Songs,
        n if n.starts_with("Songs from ") || n.starts_with("Invidious (") => ServicePurpose::Songs,
        "MusicBrainz" | "Wikidata" | "Discogs" | "AcoustID" | "fanart.tv" | "the Cover Art Archive" => {
            ServicePurpose::Facts
        }
        "LRCLIB" | "Genius" => ServicePurpose::Lyrics,
        "ListenBrainz" | "Last.fm" => ServicePurpose::Listens,
        _ => return None,
    })
}

const fn state(ok: i64, failed: i64) -> UptimeState {
    match (ok, failed) {
        (0, 0) => UptimeState::Quiet,
        // Once is no proof that it is gone.
        (0, f) if f > 1 => UptimeState::Down,
        (ok, f) if f * 5 > ok + f => UptimeState::Trouble,
        _ => UptimeState::Works,
    }
}

fn answers<'a>(rows: impl Iterator<Item = &'a ServiceHour>) -> Answers {
    let (ok, failed) = sums(rows);
    Answers { asked: u64::try_from(ok + failed).unwrap_or(0), answered: u64::try_from(ok).unwrap_or(0) }
}

fn sums<'a>(rows: impl Iterator<Item = &'a ServiceHour>) -> (i64, i64) {
    rows.fold((0, 0), |(ok, failed), r| (ok + r.ok, failed + r.failed))
}

/// One service from its hours of the last week, the oldest first.
fn told(name: &str, purpose: ServicePurpose, rows: &[ServiceHour], now: UnixMs, h: Option<&Health>) -> ServiceUptime {
    let this = now.0.div_euclid(HOUR_MS);
    let since = |hours: i64| rows.iter().filter(move |r| r.hour > this - hours);
    let waiting_until = h.and_then(|h| h.waiting_until).filter(|w| *w > now);
    let (ok, failed) = match sums(since(NOW)) {
        (0, 0) => sums(rows.last().into_iter()),
        lately => lately,
    };
    let last_failed = rows.iter().rev().find(|r| r.failed_at.is_some());
    ServiceUptime {
        name: name.strip_prefix("the ").unwrap_or(name).to_owned(),
        purpose,
        state: if waiting_until.is_some() { UptimeState::Waiting } else { state(ok, failed) },
        last_ok: rows.iter().rev().find_map(|r| r.last_ok).map(UnixMs),
        waiting_until,
        hours: (this - DAY + 1..=this)
            .map(|hour| {
                let (ok, failed) = sums(rows.iter().filter(|r| r.hour == hour));
                state(ok, failed)
            })
            .collect(),
        detail: Some(UptimeDetail {
            day: answers(since(DAY)),
            week: answers(rows.iter()),
            failed_at: last_failed.and_then(|r| r.failed_at).map(UnixMs),
            failure: last_failed.and_then(|r| r.failure.clone()),
        }),
    }
}

impl Uptime<'_> {
    /// Store what was counted since the last time.
    pub async fn keep(&self, counted: Hours, now: UnixMs) -> Result<()> {
        if counted.is_empty() {
            return Ok(());
        }
        let rows: Vec<ServiceHour> = counted
            .into_iter()
            .filter(|((_, service), _)| purpose(service).is_some())
            .map(|((hour, service), h)| {
                let (failed_at, failure) = h.failure.map_or((None, None), |(at, why)| (Some(at.0), Some(why)));
                let last_ok = h.last_ok.map(|t| t.0);
                ServiceHour { hour, service, ok: h.ok.into(), failed: h.failed.into(), last_ok, failed_at, failure }
            })
            .collect();
        let keep_from = now.0.div_euclid(HOUR_MS) - KEPT;
        write(self.store, async |tx| tx.add_service_hours(&rows, keep_from).await).await
    }

    /// Every service asked in the last week. `numbers`: with what administrators see.
    pub async fn services(&self, now: UnixMs, numbers: bool) -> Result<Vec<ServiceUptime>> {
        let rows = self.store.service_hours(UnixMs(now.0 - (WEEK - 1) * HOUR_MS)).await?;
        let mut by_name: BTreeMap<String, Vec<ServiceHour>> = BTreeMap::new();
        for r in rows {
            by_name.entry(r.service.clone()).or_default().push(r);
        }
        let health = health::snapshot();
        let mut all: Vec<ServiceUptime> = by_name
            .iter()
            .filter_map(|(name, rows)| Some(told(name, purpose(name)?, rows, now, health.get(name))))
            .collect();
        all.sort_by_key(|s| s.purpose);
        if !numbers {
            for s in &mut all {
                s.detail = None;
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use chorus_providers::health::Hour;

    use super::*;

    const NOON: UnixMs = UnixMs(500_000 * HOUR_MS + 1_000);

    fn hour(back: i64, service: &str, ok: u32, failed: u32) -> ((i64, String), Hour) {
        let at = UnixMs(NOON.0 - back * HOUR_MS);
        let counted = Hour {
            ok,
            failed,
            last_ok: (ok > 0).then_some(at),
            failure: (failed > 0).then(|| (at, "HTTP 403".to_owned())),
        };
        ((500_000 - back, service.to_owned()), counted)
    }

    #[tokio::test]
    async fn a_service_is_told_by_its_answers_of_the_last_hours_and_days() {
        let (store, _dir) = chorus_store::testutil::store().await;
        let uptime = crate::Services::new(&store).uptime();
        let counted = [
            hour(0, "Songs from YouTube", 6, 4),
            hour(3, "Songs from YouTube", 10, 0),
            hour(30, "Songs from YouTube", 5, 0),
            hour(1, "LRCLIB", 0, 3),
            hour(5, "MusicBrainz", 7, 0),
            hour(0, "YouTube's name of a video", 1, 0),
        ];
        uptime.keep(counted.into_iter().collect(), NOON).await.unwrap();
        uptime.keep([hour(0, "Songs from YouTube", 0, 2)].into_iter().collect(), NOON).await.unwrap();

        let all = uptime.services(NOON, true).await.unwrap();
        let names: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.state)).collect();
        let (works, trouble, down) = (UptimeState::Works, UptimeState::Trouble, UptimeState::Down);
        assert_eq!(names, [("Songs from YouTube", trouble), ("MusicBrainz", works), ("LRCLIB", down)]);
        let songs = all[0].detail.as_ref().unwrap();
        assert_eq!((songs.day.asked, songs.day.answered), (22, 16), "both counts of this hour, and three hours ago");
        assert_eq!((songs.week.asked, songs.week.answered), (27, 21));
        assert_eq!(songs.failure.as_deref(), Some("HTTP 403"));
        assert_eq!(all[0].hours.len(), 24);
        assert_eq!((all[0].hours[23], all[0].hours[20], all[0].hours[0]), (trouble, works, UptimeState::Quiet));
        assert!(uptime.services(NOON, false).await.unwrap().iter().all(|s| s.detail.is_none()));
    }

    #[test]
    fn one_failure_alone_is_trouble_and_not_the_end() {
        assert_eq!(state(0, 1), UptimeState::Trouble);
        assert_eq!(state(0, 2), UptimeState::Down);
        assert_eq!(state(4, 1), UptimeState::Works, "one in five");
        assert_eq!(state(0, 0), UptimeState::Quiet);
    }
}
