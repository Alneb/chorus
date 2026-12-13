//! How a stream is delivered (SETTINGS.md §Playback quality; owner, session 009): a preset per
//! network, one setting per person, optionally overridden per device.
//!
//! **Which copy** plays is the copy rules' business (COPY-RULES.md). This is only what happens to
//! the chosen copy on the way: the original bytes, or a transcode to Opus or MP3 at a bitrate.
//! A request that names a format or a bitrate cap itself (a Subsonic app's `maxBitRate`, a
//! client's `format=raw`) wins over the setting.

use serde::{Deserialize, Serialize};

use crate::copy_rule::Network;

crate::wire_enum! {
    /// Formats chorus transcodes to.
    pub enum StreamFormat {
        /// Opus in Ogg: the best quality per bit; the default.
        Opus = "opus",
        /// MP3, for clients that can't play Opus.
        Mp3 = "mp3",
    }
}

impl StreamFormat {
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Opus => "audio/ogg",
            Self::Mp3 => "audio/mpeg",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Mp3 => "mp3",
        }
    }

    /// The bitrate when a request names the format but no cap.
    pub const fn default_kbps(self) -> u32 {
        match self {
            Self::Opus => 128,
            Self::Mp3 => 192,
        }
    }
}

crate::wire_enum! {
    /// A delivery preset. The MP3 ones are for players without Opus.
    pub enum Quality {
        /// The file as it is (a lossless file stays lossless).
        Original = "original",
        /// Opus 192 kbps.
        High = "high",
        /// Opus 128 kbps: transparent for nearly everyone.
        Normal = "normal",
        /// Opus 64 kbps: still good, for a thin connection or a data cap.
        Low = "low",
        /// MP3 320 kbps.
        Mp3High = "mp3_high",
        /// MP3 192 kbps.
        Mp3Normal = "mp3_normal",
        /// MP3 128 kbps.
        Mp3Low = "mp3_low",
    }
}

impl Quality {
    /// The transcode target, or `None` for the original. A source already in that format at
    /// or under that bitrate is still sent as it is (the transcoder's `decide`).
    pub const fn target(self) -> Option<(StreamFormat, u32)> {
        match self {
            Self::Original => None,
            Self::High => Some((StreamFormat::Opus, 192)),
            Self::Normal => Some((StreamFormat::Opus, 128)),
            Self::Low => Some((StreamFormat::Opus, 64)),
            Self::Mp3High => Some((StreamFormat::Mp3, 320)),
            Self::Mp3Normal => Some((StreamFormat::Mp3, 192)),
            Self::Mp3Low => Some((StreamFormat::Mp3, 128)),
        }
    }
}

/// A preset for each network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StreamQuality {
    pub wifi: Quality,
    pub mobile: Quality,
}

impl Default for StreamQuality {
    /// The original at home, Opus 128 on mobile data.
    fn default() -> Self {
        Self { wifi: Quality::Original, mobile: Quality::Normal }
    }
}

impl StreamQuality {
    /// The preset for a request on `network`. One that doesn't say (`Any`: the web player) gets
    /// Wi-Fi's. Subsonic apps are asked as `Mobile` by their adapter (owner, session 010).
    pub const fn on(self, network: Network) -> Quality {
        match network {
            Network::Mobile => self.mobile,
            Network::Wifi | Network::Any => self.wifi,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsaid_network_gets_the_wifi_preset() {
        let q = StreamQuality::default();
        assert_eq!(q.on(Network::Any), Quality::Original);
        assert_eq!(q.on(Network::Wifi), Quality::Original);
        assert_eq!(q.on(Network::Mobile), Quality::Normal);
        let phone = StreamQuality { wifi: Quality::High, mobile: Quality::Low };
        assert_eq!(phone.on(Network::Any), Quality::High);
    }

    #[test]
    fn presets_name_their_targets() {
        assert_eq!(Quality::Original.target(), None);
        assert_eq!(Quality::Normal.target(), Some((StreamFormat::Opus, 128)));
        assert_eq!(Quality::Mp3High.target(), Some((StreamFormat::Mp3, 320)));
        assert!(Quality::ALL.iter().filter_map(|q| q.target()).all(|(_, k)| (32..=320).contains(&k)));
    }

    #[test]
    fn the_setting_is_json_with_wire_names() {
        let q = StreamQuality { wifi: Quality::Original, mobile: Quality::Mp3Low };
        let text = serde_json::to_string(&q).unwrap();
        assert_eq!(text, r#"{"wifi":"original","mobile":"mp3_low"}"#);
        assert_eq!(serde_json::from_str::<StreamQuality>(&text).unwrap(), q);
    }
}
