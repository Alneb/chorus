//! The user's own settings as a settings screen shows and changes them (SETTINGS.md; TUI.md
//! §Settings): playback quality per network, "show hidden", and the scrobble accounts
//! (read-only here). Reads come from the mirror (offline too); changes are online-only writes
//! through `PATCH /api/me/settings` (a late replay could undo a newer change made elsewhere,
//! the owner's rule for unsafe writes), then a sync pass brings them into the mirror.
//!
//! **Per-device quality:** a device key reads and sets its OWN device's override
//! (`/api/devices/{id}/stream-quality`, owner, session 012): [`device_quality`],
//! [`set_device_quality`], online only. A settings screen cycles it with [`step_device`].
//!
//! **Scrobble accounts** [G-215]: online only (`/api/sinks`, scope `scrobble`); a screen lists
//! them with [`account_line`] and [`account_detail`], links one with [`connect_listenbrainz`] or
//! [`start_lastfm`] then [`finish_lastfm`] (which tells "not approved yet" apart from a failure).

use chorus_domain::id::DeviceUid;
use chorus_domain::outbox::DeliveryState;
use chorus_domain::quality::{Quality, StreamQuality};
use chorus_domain::shuffle::Algorithm;
use chorus_wire::settings::{UserSettingsDto, UserSettingsPatch};
use chorus_wire::sinks::{AccountTarget, SinkDto};
use reqwest::StatusCode;

use crate::api::Failure;
use crate::client::Client;
use crate::reads::{ReadError, Reads};

/// The two networks a person sets a preset for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Net {
    Wifi,
    Mobile,
}

impl Net {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Mobile => "mobile data",
        }
    }

    pub const fn of(self, q: StreamQuality) -> Quality {
        match self {
            Self::Wifi => q.wifi,
            Self::Mobile => q.mobile,
        }
    }

    const fn with(self, mut q: StreamQuality, value: Quality) -> StreamQuality {
        match self {
            Self::Wifi => q.wifi = value,
            Self::Mobile => q.mobile = value,
        }
        q
    }
}

/// "Original", "High · Opus 192 kbps".
pub fn quality_label(q: Quality) -> String {
    let name = match q {
        Quality::Original => return "Original (as stored)".to_owned(),
        Quality::High | Quality::Mp3High => "High",
        Quality::Normal | Quality::Mp3Normal => "Normal",
        Quality::Low | Quality::Mp3Low => "Low",
    };
    match q.target() {
        Some((format, kbps)) => format!("{name} · {} {kbps} kbps", format.extension()),
        None => name.to_owned(),
    }
}

/// The next (or previous) preset, wrapping.
pub fn step(q: Quality, forward: bool) -> Quality {
    let all = Quality::ALL;
    let i = all.iter().position(|x| *x == q).unwrap_or(0);
    let n = all.len();
    all[if forward { (i + 1) % n } else { (i + n - 1) % n }]
}

/// This device's override, as a settings row cycles it: following the account's setting, or
/// one preset for both networks (a device that wants different presets per network sets them
/// in the web UI's Devices page).
pub fn device_label(q: Option<StreamQuality>) -> String {
    match q {
        None => "follows your setting".to_owned(),
        Some(q) if q.wifi == q.mobile => quality_label(q.wifi),
        Some(q) => format!("Wi-Fi {} · mobile {}", quality_label(q.wifi), quality_label(q.mobile)),
    }
}

/// The next (or previous) override: "follows your setting", then every preset, wrapping.
pub fn step_device(q: Option<StreamQuality>, forward: bool) -> Option<StreamQuality> {
    let all: Vec<Option<Quality>> = std::iter::once(None).chain(Quality::ALL.iter().copied().map(Some)).collect();
    // A per-network override counts as its Wi-Fi preset for stepping.
    let now = q.map(|q| q.wifi);
    let i = all.iter().position(|x| *x == now).unwrap_or(0);
    let n = all.len();
    all[if forward { (i + 1) % n } else { (i + n - 1) % n }].map(|v| StreamQuality { wifi: v, mobile: v })
}

/// This device's own override, read from the server (online only).
pub async fn device_quality(client: &Client, device: DeviceUid) -> Result<Option<StreamQuality>, Failure> {
    client.api().device_stream_quality(device).await.map(|d| d.quality)
}

/// Set or (`None`) clear this device's override; answers it as the server now holds it.
pub async fn set_device_quality(
    client: &Client,
    device: DeviceUid,
    quality: Option<StreamQuality>,
) -> Result<Option<StreamQuality>, Failure> {
    client.api().set_device_stream_quality(device, quality).await.map(|d| d.quality)
}

/// The settings as mirrored (the defaults before the first sync brought them).
pub async fn current(client: &Client) -> Result<UserSettingsDto, ReadError> {
    match client.reads().my_settings().await {
        Ok(s) => Ok(s),
        Err(ReadError::NotFound) => Ok(UserSettingsDto::default()),
        Err(e) => Err(e),
    }
}

/// Set one network's preset; answers every setting as the server now holds them.
pub async fn set_quality(
    client: &Client,
    now: StreamQuality,
    net: Net,
    value: Quality,
) -> Result<UserSettingsDto, Failure> {
    let patch = UserSettingsPatch { stream_quality: Some(net.with(now, value)), ..UserSettingsPatch::default() };
    client.api().set_my_settings(&patch).await
}

/// Pick the shuffler `r` turns on (owner, 2026-12-11: the algorithm is a setting, the key only
/// toggles); answers every setting as the server now holds them.
pub async fn set_shuffle_algorithm(client: &Client, algorithm: Algorithm) -> Result<UserSettingsDto, Failure> {
    let patch = UserSettingsPatch { shuffle_algorithm: Some(algorithm), ..UserSettingsPatch::default() };
    client.api().set_my_settings(&patch).await
}

/// The next (or previous) shuffler in a settings row: in the order of [`Algorithm::ALL`], round.
pub const fn step_algorithm(a: Algorithm, forward: bool) -> Algorithm {
    match (a, forward) {
        (Algorithm::Spread, true) | (Algorithm::Forgotten, false) => Algorithm::Weighted,
        (Algorithm::Weighted, true) | (Algorithm::Unplayed, false) => Algorithm::Forgotten,
        (Algorithm::Forgotten, true) | (Algorithm::Pure, false) => Algorithm::Unplayed,
        (Algorithm::Unplayed, true) | (Algorithm::Spread, false) => Algorithm::Pure,
        (Algorithm::Pure, true) | (Algorithm::Weighted, false) => Algorithm::Spread,
    }
}

/// What a settings row shows for a shuffler.
pub const fn algorithm_label(a: Algorithm) -> &'static str {
    match a {
        Algorithm::Spread => "balanced · artists kept apart, a little of your taste",
        Algorithm::Weighted => "favourites · what you love and play most",
        Algorithm::Forgotten => "forgotten · not heard in a long time",
        Algorithm::Unplayed => "never played",
        Algorithm::Pure => "random · plain chance",
    }
}

/// Change any of the user's settings.
pub async fn change(client: &Client, patch: &UserSettingsPatch) -> Result<UserSettingsDto, Failure> {
    client.api().set_my_settings(patch).await
}

/// One line per scrobble account: "listenbrainz · alice at https://api.listenbrainz.org · on".
pub fn account_line(s: &SinkDto) -> String {
    let state = if s.enabled { s.state.as_str().replace('_', " ") } else { "off".to_owned() };
    format!("{} · {} at {} · {state}", s.protocol.as_str(), s.account_name, s.base_url)
}

/// What waits and what went wrong: "12 waiting · 3 held · last error: rate limited (…)";
/// empty when there is nothing to say.
pub fn account_detail(s: &SinkDto) -> String {
    let count = |state| s.listens.iter().chain(&s.jobs).filter(|c| c.state == state).map(|c| c.count).sum::<u64>();
    let mut parts = Vec::new();
    for (state, word) in
        [(DeliveryState::Pending, "waiting"), (DeliveryState::Held, "held"), (DeliveryState::Failed, "failed")]
    {
        let n = count(state);
        if n > 0 {
            parts.push(format!("{n} {word}"));
        }
    }
    if let Some(e) = &s.last_error {
        parts.push(format!("last error: {} ({})", e.class.as_str().replace('_', " "), e.text));
    }
    parts.join(" · ")
}

/// Connect a ListenBrainz account at listenbrainz.org (or replace its token); the server checks
/// the token first.
pub async fn connect_listenbrainz(client: &Client, token: &str) -> Result<SinkDto, Failure> {
    client.api().set_listenbrainz_token(token.trim(), AccountTarget::default()).await
}

/// Start linking Last.fm: the page to approve chorus on, and the token to finish with.
pub async fn start_lastfm(client: &Client) -> Result<chorus_wire::sinks::LastFmStarted, Failure> {
    client.api().lastfm_start(AccountTarget::default()).await
}

/// How finishing a Last.fm link went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linked {
    Done(SinkDto),
    /// The person hasn't approved it yet: approve on the page, then finish again.
    NotApproved,
}

/// Finish linking Last.fm (the server answers 409 until the person approved it).
pub async fn finish_lastfm(client: &Client, token: &str) -> Result<Linked, Failure> {
    match client.api().lastfm_finish(token).await {
        Ok(s) => Ok(Linked::Done(s)),
        Err(Failure::Status { status, .. }) if status == StatusCode::CONFLICT => Ok(Linked::NotApproved),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_override_cycles_through_follow_and_every_preset() {
        let mut q = None;
        let mut seen = vec![device_label(q)];
        for _ in 0..Quality::ALL.len() {
            q = step_device(q, true);
            seen.push(device_label(q));
        }
        assert_eq!(seen[0], "follows your setting");
        assert_eq!(seen.len(), Quality::ALL.len() + 1);
        assert_eq!(step_device(q, true), None, "wraps back to following");
        assert_eq!(step_device(None, false), q, "and backwards");
    }

    #[test]
    fn the_shuffler_row_cycles_every_algorithm_both_ways() {
        let mut a = Algorithm::Spread;
        let mut seen = Vec::new();
        for _ in Algorithm::ALL {
            seen.push(a);
            a = step_algorithm(a, true);
        }
        assert_eq!(seen, Algorithm::ALL);
        assert_eq!(a, Algorithm::Spread);
        for x in seen {
            assert_eq!(step_algorithm(step_algorithm(x, true), false), x);
        }
    }

    #[test]
    fn the_account_detail_names_what_waits_and_the_last_failure() {
        use chorus_domain::id::ScrobbleAccountUid;
        use chorus_domain::outbox::{AccountState, BaseUrl, FailureClass, Sink};
        use chorus_wire::sinks::{SinkFailure, StateCount};
        let c = |state, count| StateCount { state, count };
        let mut s = SinkDto {
            id: ScrobbleAccountUid::from_u128(1),
            protocol: Sink::ListenBrainz,
            base_url: BaseUrl::parse("https://api.listenbrainz.org").unwrap(),
            user: "owner".into(),
            account_name: "alice".into(),
            enabled: true,
            state: AccountState::Active,
            last_error: None,
            last_ok_at: None,
            listens: vec![c(DeliveryState::Sent, 900), c(DeliveryState::Pending, 10), c(DeliveryState::Held, 3)],
            jobs: vec![c(DeliveryState::Pending, 2)],
        };
        assert_eq!(account_detail(&s), "12 waiting · 3 held", "sent is not news; listens and jobs add up");
        s.last_error = Some(SinkFailure {
            class: FailureClass::RateLimited,
            text: "slow down".into(),
            at: chorus_domain::time::UnixMs(0),
        });
        assert_eq!(account_detail(&s), "12 waiting · 3 held · last error: rate limited (slow down)");
        s.listens.clear();
        s.jobs.clear();
        s.last_error = None;
        assert_eq!(account_detail(&s), "");
    }

    #[test]
    fn steps_wrap_both_ways() {
        assert_eq!(step(Quality::Original, true), Quality::ALL[1]);
        assert_eq!(step(Quality::Original, false), *Quality::ALL.last().unwrap());
        for q in Quality::ALL {
            assert_eq!(step(step(*q, true), false), *q);
        }
    }

    #[test]
    fn labels_say_the_format_and_bitrate() {
        assert_eq!(quality_label(Quality::Normal), "Normal · opus 128 kbps");
        assert_eq!(quality_label(Quality::Mp3High), "High · mp3 320 kbps");
        assert!(quality_label(Quality::Original).starts_with("Original"));
    }

    #[test]
    fn a_network_changes_alone() {
        let q = StreamQuality::default();
        let changed = Net::Mobile.with(q, Quality::Low);
        assert_eq!((changed.wifi, changed.mobile), (q.wifi, Quality::Low));
        assert_eq!(Net::Wifi.of(changed), q.wifi);
    }
}
