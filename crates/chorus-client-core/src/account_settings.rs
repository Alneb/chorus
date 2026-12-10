//! The user's own settings as a settings screen shows and changes them (SETTINGS.md; TUI.md
//! §Settings): playback quality per network, "show hidden", and the scrobble accounts
//! (read-only here). Reads come from the mirror (offline too); changes are online-only writes
//! through `PATCH /api/me/settings` (a late replay could undo a newer change made elsewhere,
//! the owner's rule for unsafe writes), then a sync pass brings them into the mirror.
//!
//! **Per-device quality:** `/api/devices/{id}/stream-quality` takes a browser session only, so
//! a device key (this client) can't read or set its own override: [`DEVICE_OVERRIDE_NOTE`].

use chorus_domain::quality::{Quality, StreamQuality};
use chorus_wire::settings::{UserSettingsDto, UserSettingsPatch};
use chorus_wire::sinks::SinkDto;

use crate::api::Failure;
use crate::client::Client;
use crate::reads::{ReadError, Reads};

/// What a settings screen says about the per-device override.
pub const DEVICE_OVERRIDE_NOTE: &str = "set in the web UI (Devices): the server lets only a browser session change it";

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

pub async fn set_show_hidden(client: &Client, on: bool) -> Result<UserSettingsDto, Failure> {
    let patch = UserSettingsPatch { show_hidden: Some(on), ..UserSettingsPatch::default() };
    client.api().set_my_settings(&patch).await
}

/// One line per scrobble account: "listenbrainz · alice at https://api.listenbrainz.org · on".
pub fn account_line(s: &SinkDto) -> String {
    let state = if s.enabled { s.state.as_str().replace('_', " ") } else { "off".to_owned() };
    format!("{} · {} at {} · {state}", s.protocol.as_str(), s.account_name, s.base_url)
}

#[cfg(test)]
mod tests {
    use super::*;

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
