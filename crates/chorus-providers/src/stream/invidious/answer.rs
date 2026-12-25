//! What an Invidious site answers: whether it is what was asked for, why not, and the formats it lists.

use chorus_domain::time::UnixMs;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, HeaderMap};
use serde::Deserialize;

use super::FORMATS;
use crate::http::{self, now};

/// Why a site gave no audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Trouble {
    /// It has none of this song: nothing against the site.
    Song(String),
    /// It doesn't answer, or not with what was asked for.
    Down(String),
    /// Too many requests; when to come back, if it said so.
    Wait(String, Option<UnixMs>),
    /// It lets only people in, or nobody use its API.
    TurnedAway(String),
}

impl Trouble {
    pub(super) fn why(&self) -> &str {
        let (Self::Song(why) | Self::Down(why) | Self::Wait(why, _) | Self::TurnedAway(why)) = self;
        why
    }

    /// A request that got no answer.
    pub(super) fn unreached(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            return Self::too_slow();
        }
        Self::Down(http::clip(&format!("no answer: {}", e.without_url())))
    }

    pub(super) fn too_slow() -> Self {
        Self::Down("it took too long".to_owned())
    }
}

/// What a request should bring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wanted {
    Json,
    Audio,
}

/// Whether an answer is as [`Wanted`], by its status and headers.
pub(super) fn as_wanted(status: StatusCode, headers: &HeaderMap, wanted: Wanted) -> Result<(), Trouble> {
    let kind = kind_of(headers);
    let said = format!("HTTP {}", status.as_u16());
    // Cloudflare says it like this, with a 403 or a 503.
    if headers.get("cf-mitigated").is_some_and(|v| v == "challenge") {
        return Err(Trouble::TurnedAway("it shows a bot check".to_owned()));
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(Trouble::Wait(said, http::retry_after(headers, now())));
    }
    if status.is_server_error() {
        return Err(Trouble::Down(said));
    }
    let api_refused = wanted == Wanted::Json && status == StatusCode::FORBIDDEN;
    if api_refused || status == StatusCode::UNAUTHORIZED {
        return Err(Trouble::TurnedAway(format!("it doesn't let chorus use its API ({said})")));
    }
    if kind.contains("html") {
        return Err(Trouble::TurnedAway(format!("it shows a web page (a bot check or a login?) instead ({said})")));
    }
    if !status.is_success() {
        let none = matches!(status, StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND);
        return Err(if none && wanted == Wanted::Json { Trouble::Song(said) } else { Trouble::Down(said) });
    }
    let right = match wanted {
        Wanted::Json => kind.contains("json"),
        Wanted::Audio => is_audio(headers),
    };
    if right { Ok(()) } else { Err(Trouble::Down(http::clip(&format!("it sent {kind:?} instead")))) }
}

/// The reason in the `body` of an error: the site's own, or what YouTube told it.
pub(super) fn reason_in(body: &str) -> Option<String> {
    serde_json::from_str::<Video>(body).ok()?.error
}

/// Whether YouTube's reason is about this one video: removed, private, not for this country or age. Any other ("Sign in
/// to confirm you're not a bot") is the site's own trouble.
pub(super) fn about_the_video(why: &str) -> bool {
    let said = why.to_lowercase();
    ["this video", "video unavailable", "confirm your age"].iter().any(|w| said.contains(w))
}

pub(super) fn kind_of(headers: &HeaderMap) -> String {
    headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase()
}

/// Whether an answer says that it is audio, and no page or message.
pub(in crate::stream) fn is_audio(headers: &HeaderMap) -> bool {
    let kind = kind_of(headers);
    ["audio/", "video/", "application/octet-stream"].iter().any(|k| kind.starts_with(k))
}

/// A video as `/api/v1/videos/{id}` tells it. Numbers come as numbers or as text.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Video {
    #[serde(default, rename = "lengthSeconds")]
    pub(super) length: serde_json::Value,
    #[serde(default, rename = "adaptiveFormats")]
    pub(super) formats: Vec<ListedFormat>,
    #[serde(default)]
    pub(super) error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ListedFormat {
    #[serde(default)]
    pub(super) itag: serde_json::Value,
    /// `audio/webm; codecs="opus"`.
    #[serde(default, rename = "type")]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) bitrate: serde_json::Value,
    #[serde(default)]
    pub(super) clen: serde_json::Value,
}

pub(super) fn number(v: &serde_json::Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// An audio format chorus can keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Format {
    pub(super) itag: u64,
    pub(super) container: &'static str,
    pub(super) codec: String,
    pub(super) bitrate: u64,
    /// Of the files listed under this number: dubbed voices share one, and only the number can be asked for.
    pub(super) sizes: Vec<u64>,
}

impl Format {
    pub(super) fn of(f: &ListedFormat) -> Option<Self> {
        let (kind, codecs) = f.kind.split_once(';').unwrap_or((f.kind.as_str(), ""));
        let container = match kind.trim() {
            "audio/webm" => "webm",
            "audio/mp4" => "m4a",
            _ => return None,
        };
        let codec = codecs.trim().strip_prefix("codecs=").unwrap_or_default().trim_matches('"').to_owned();
        let sizes = number(&f.clen).filter(|n| *n > 0).into_iter().collect();
        Some(Self { itag: number(&f.itag)?, container, codec, bitrate: number(&f.bitrate).unwrap_or(0), sizes })
    }
}

impl Video {
    /// The formats to try: the best Opus (what YouTube itself is asked for), the best of the others, then the rest.
    pub(super) fn to_try(&self) -> Vec<Format> {
        let mut all: Vec<Format> = Vec::new();
        for f in self.formats.iter().filter_map(Format::of) {
            match all.iter_mut().find(|known| known.itag == f.itag) {
                Some(known) => known.sizes.extend(f.sizes),
                None => all.push(f),
            }
        }
        all.sort_by_key(|f| std::cmp::Reverse(f.bitrate));
        let (opus, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|f| f.codec == "opus");
        let (mut opus, mut others) = (opus.into_iter(), others.into_iter());
        let best = [opus.next(), others.next()];
        best.into_iter().flatten().chain(opus).chain(others).take(FORMATS).collect()
    }
}
