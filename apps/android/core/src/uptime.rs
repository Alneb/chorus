//! Which outside services work, in words: YouTube, MusicBrainz and the others the server asks.

use std::sync::Arc;

use chorus_wire::uptime::{Answers, ServicePurpose, ServiceUptime, Services, UptimeState};

use crate::app::Chorus;
use crate::views::Trouble;

/// Services for one purpose, under its name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServiceGroup {
    pub title: String,
    pub services: Vec<ServiceNow>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServiceNow {
    pub name: String,
    /// "Works", "Not answering".
    pub says: String,
    pub well: bool,
    pub last_ok_ms: Option<i64>,
    /// How often it answered, and the last error: only for administrators.
    pub numbers: Vec<String>,
    /// The last 24 hours, this one last.
    pub hours: Vec<ServiceHourState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ServiceHourState {
    Good,
    Some,
    Bad,
    Quiet,
}

#[uniffi::export]
impl Chorus {
    /// The services the server asked in the last week, by what they are for.
    pub async fn services(self: Arc<Self>) -> Result<Vec<ServiceGroup>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { Ok(groups(&live.session.client.api().services().await.map_err(Trouble::of)?)) }).await
    }
}

fn groups(all: &Services) -> Vec<ServiceGroup> {
    let titles = [
        (ServicePurpose::Songs, "Songs"),
        (ServicePurpose::Facts, "Names, albums and pictures"),
        (ServicePurpose::Lyrics, "Lyrics"),
        (ServicePurpose::Listens, "Listens and recommendations"),
    ];
    titles
        .into_iter()
        .map(|(purpose, title)| ServiceGroup {
            title: title.to_owned(),
            services: all
                .services
                .iter()
                .filter(|s| s.purpose == purpose)
                .map(|s| one(s, all.youtube_cookies))
                .collect(),
        })
        .filter(|g| !g.services.is_empty())
        .collect()
}

fn one(s: &ServiceUptime, cookies: Option<bool>) -> ServiceNow {
    let mut numbers = Vec::new();
    if let Some(d) = &s.detail {
        numbers.push(format!("{} today, {} this week", share(d.day), share(d.week)));
        if let Some(why) = &d.failure {
            numbers.push(format!("Last error: {why}"));
        }
    }
    if s.name == "YouTube"
        && let Some(accepted) = cookies
    {
        let say = if accepted { "The uploaded cookies work" } else { "YouTube no longer accepts the uploaded cookies" };
        numbers.push(say.to_owned());
    }
    ServiceNow {
        name: s.name.clone(),
        says: says(s.state).to_owned(),
        well: s.state == UptimeState::Works,
        last_ok_ms: s.last_ok.map(|t| t.0),
        numbers,
        hours: s.hours.iter().map(|h| hour(*h)).collect(),
    }
}

const fn says(state: UptimeState) -> &'static str {
    match state {
        UptimeState::Works => "Works",
        UptimeState::Trouble => "Fails sometimes",
        UptimeState::Down => "Not answering",
        UptimeState::Waiting => "Asked us to wait",
        UptimeState::Quiet => "Not asked",
    }
}

const fn hour(state: UptimeState) -> ServiceHourState {
    match state {
        UptimeState::Works => ServiceHourState::Good,
        UptimeState::Trouble | UptimeState::Waiting => ServiceHourState::Some,
        UptimeState::Down => ServiceHourState::Bad,
        UptimeState::Quiet => ServiceHourState::Quiet,
    }
}

/// "95 % of 120".
fn share(a: Answers) -> String {
    if a.asked == 0 {
        return "not asked".to_owned();
    }
    format!("{} % of {} answered", a.answered * 100 / a.asked, a.asked)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn services_are_told_by_purpose_and_numbers_only_when_they_came() {
        let one = |name: &str, purpose: &str, state: &str| json!({"name": name, "purpose": purpose, "state": state, "last_ok": 5, "hours": ["quiet", "down", "works"]});
        let mut youtube = one("YouTube", "songs", "trouble");
        youtube["detail"] = json!({"day": {"asked": 40, "answered": 38}, "week": {"asked": 0, "answered": 0}, "failed_at": 4, "failure": "HTTP 403"});
        let all: Services = serde_json::from_value(
            json!({"services": [youtube, one("LRCLIB", "lyrics", "works")], "youtube_cookies": false}),
        )
        .unwrap();
        let got = groups(&all);
        assert_eq!(got.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Songs", "Lyrics"]);
        let youtube = &got[0].services[0];
        assert_eq!((youtube.says.as_str(), youtube.well), ("Fails sometimes", false));
        assert_eq!(
            youtube.numbers,
            [
                "95 % of 40 answered today, not asked this week",
                "Last error: HTTP 403",
                "YouTube no longer accepts the uploaded cookies"
            ]
        );
        assert_eq!(youtube.hours, [ServiceHourState::Quiet, ServiceHourState::Bad, ServiceHourState::Good]);
        assert_eq!(got[1].services[0].numbers, Vec::<String>::new());
    }
}
