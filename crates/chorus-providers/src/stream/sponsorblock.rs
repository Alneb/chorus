//! SponsorBlock: the non-music parts of a YouTube video (G-256), as a [`SkipSource`] for the
//! stream providers, beside the YouTube code it serves (owner, session 017). chorus-domain holds
//! only the general skip model; [`Category`], SponsorBlock's vocabulary, stays private here.
//!
//! **Privacy:** the request names only the first [`PREFIX_LEN`] hex characters of the video id's
//! SHA-256 (SponsorBlock's `/api/skipSegments/:sha256HashPrefix`); the answer lists every video
//! sharing the prefix and we keep ours. yt-dlp's `SponsorBlockPP` (Unlicense) asks the same way;
//! its category list was the reference.
//!
//! **Licence:** SponsorBlock's API and database are CC BY-NC-SA 4.0, so this is an optional,
//! runtime-fetched extra: never bundled, off by default (CREDITS.md).

use chorus_domain::skip::{SkipKind, SkipSegment};
use chorus_domain::stream::VideoId;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::BoxFuture;
use super::skips::{SkipError, SkipSource};
use crate::http::{self, Answer, ProviderError};

pub const DEFAULT_BASE: &str = "https://sponsor.ajay.app";
/// Hex characters of the hash sent: many videos share one prefix.
const PREFIX_LEN: usize = 5;
const SERVICE: &str = "SponsorBlock";

chorus_domain::wire_enum! {
    /// SponsorBlock's segment categories that can be skipped, by its own names.
    enum Category {
        MusicOfftopic = "music_offtopic",
        Sponsor = "sponsor",
        SelfPromo = "selfpromo",
        Interaction = "interaction",
        Intro = "intro",
        Outro = "outro",
        Preview = "preview",
        Filler = "filler",
    }
}

impl Category {
    /// The category in chorus's words.
    const fn kind(self) -> SkipKind {
        match self {
            Self::MusicOfftopic => SkipKind::NonMusic,
            Self::Sponsor => SkipKind::Sponsor,
            Self::SelfPromo => SkipKind::SelfPromo,
            Self::Interaction => SkipKind::Interaction,
            Self::Intro => SkipKind::Intro,
            Self::Outro => SkipKind::Outro,
            Self::Preview => SkipKind::Preview,
            Self::Filler => SkipKind::Filler,
        }
    }
}

/// The SponsorBlock client.
#[derive(Debug, Clone)]
pub struct SponsorBlock {
    http: reqwest::Client,
    base: String,
    kinds: Vec<SkipKind>,
}

impl SponsorBlock {
    /// A client for `base` that reports segments of `kinds`. It names itself only `chorus/x.y`.
    pub fn new(base: &str, kinds: &[SkipKind]) -> Result<Self, ProviderError> {
        Ok(Self { http: http::client()?, base: base.trim_end_matches('/').to_owned(), kinds: kinds.to_vec() })
    }

    async fn fetch(&self, video: &VideoId) -> Result<Vec<SkipSegment>, SkipError> {
        let wanted = Category::ALL.iter().filter(|c| self.kinds.contains(&c.kind()));
        let names: Vec<&str> = wanted.map(|c| c.as_str()).collect();
        let names = serde_json::to_string(&names).map_err(|e| SkipError::Shape(e.to_string()))?;
        let resp = self
            .http
            .get(format!("{}/api/skipSegments/{}", self.base, hash_prefix(video)))
            .query(&[("categories", names.as_str()), ("actionTypes", "[\"skip\"]")])
            .send()
            .await
            .map_err(|e| ProviderError::from_transport(&e, SERVICE))?;
        match resp.status().as_u16() {
            200 => parse(&http::read_body(resp, Answer::Page, SERVICE).await?, video, &self.kinds),
            // No video with this prefix has segments.
            404 => Ok(Vec::new()),
            status => Err(SkipError::Status(status)),
        }
    }
}

impl SkipSource for SponsorBlock {
    fn segments<'a>(&'a self, video: &'a VideoId) -> BoxFuture<'a, Result<Vec<SkipSegment>, SkipError>> {
        Box::pin(self.fetch(video))
    }
}

/// The first [`PREFIX_LEN`] hex characters of the video id's SHA-256.
fn hash_prefix(video: &VideoId) -> String {
    let mut hex = hex::encode(Sha256::digest(video.as_str().as_bytes()));
    hex.truncate(PREFIX_LEN);
    hex
}

#[derive(Deserialize)]
struct VideoSegments {
    #[serde(rename = "videoID")]
    video_id: String,
    segments: Vec<RawSegment>,
}

#[derive(Deserialize)]
struct RawSegment {
    segment: [f64; 2],
    category: String,
    #[serde(rename = "actionType")]
    action_type: String,
}

/// `video`'s skip segments out of an answer for its whole hash prefix; unknown categories, other
/// action types (mute, chapters) and malformed times are dropped.
fn parse(body: &str, video: &VideoId, wanted: &[SkipKind]) -> Result<Vec<SkipSegment>, SkipError> {
    let all: Vec<VideoSegments> = serde_json::from_str(body).map_err(|e| SkipError::Shape(e.to_string()))?;
    let ours = all.into_iter().filter(|v| v.video_id == video.as_str()).flat_map(|v| v.segments);
    Ok(ours
        .filter(|s| s.action_type == "skip")
        .filter_map(|s| {
            let kind = Category::parse(&s.category).map(Category::kind).filter(|k| wanted.contains(k))?;
            SkipSegment::from_secs(s.segment[0], s.segment[1], kind)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use chorus_domain::skip::DEFAULT_SKIPS;

    use super::*;

    #[test]
    fn only_a_hash_prefix_leaves_the_server() {
        let v = VideoId::parse("4IJI6soiQhI").unwrap();
        let p = hash_prefix(&v);
        assert_eq!(p.len(), PREFIX_LEN);
        assert!(p.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!p.contains("4IJI"));
    }

    #[test]
    fn our_video_s_skip_segments_are_kept_and_the_rest_dropped() {
        let v = VideoId::parse("4IJI6soiQhI").unwrap();
        // SponsorBlock's answer shape (API docs): every video sharing the prefix.
        let body = r#"[
          {"videoID": "4IJI6soiQhI", "segments": [
            {"segment": [0.0, 14.2], "UUID": "a", "category": "music_offtopic", "actionType": "skip", "locked": 0, "votes": 3, "videoDuration": 264.1, "description": ""},
            {"segment": [250.5, 264.1], "UUID": "b", "category": "outro", "actionType": "skip", "locked": 0, "votes": 1, "videoDuration": 264.1, "description": ""},
            {"segment": [100.0, 110.0], "UUID": "c", "category": "filler", "actionType": "skip", "locked": 0, "votes": 0, "videoDuration": 264.1, "description": ""},
            {"segment": [30.0, 40.0], "UUID": "d", "category": "sponsor", "actionType": "mute", "locked": 0, "votes": 0, "videoDuration": 264.1, "description": ""},
            {"segment": [50.0, 40.0], "UUID": "e", "category": "intro", "actionType": "skip", "locked": 0, "votes": 0, "videoDuration": 264.1, "description": ""},
            {"segment": [60.0, 70.0], "UUID": "f", "category": "something_new", "actionType": "skip", "locked": 0, "votes": 0, "videoDuration": 264.1, "description": ""}
          ]},
          {"videoID": "zzzzzzzzzzz", "segments": [
            {"segment": [0.0, 5.0], "UUID": "g", "category": "intro", "actionType": "skip", "locked": 0, "votes": 0, "videoDuration": 9.0, "description": ""}
          ]}
        ]"#;
        let segs = parse(body, &v, &DEFAULT_SKIPS).unwrap();
        assert_eq!(
            segs,
            [
                SkipSegment { start_ms: 0, end_ms: 14_200, kind: SkipKind::NonMusic },
                SkipSegment { start_ms: 250_500, end_ms: 264_100, kind: SkipKind::Outro },
            ]
        );
        assert!(parse("{\"not\": \"a list\"}", &v, &DEFAULT_SKIPS).is_err());
    }

    /// A SponsorBlock on localhost that answers every request with `status`.
    async fn answering(status: axum::http::StatusCode, body: &'static str) -> SponsorBlock {
        let app = axum::Router::new()
            .route("/api/skipSegments/{prefix}", axum::routing::get(move || async move { (status, body) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        SponsorBlock::new(&base, &DEFAULT_SKIPS).unwrap()
    }

    #[tokio::test]
    async fn a_404_means_no_segments_and_a_500_is_an_error() {
        use axum::http::StatusCode;
        let v = VideoId::parse("4IJI6soiQhI").unwrap();
        let body = r#"[{"videoID": "4IJI6soiQhI", "segments": [{"segment": [0, 9], "category": "intro", "actionType": "skip"}]}]"#;
        let intro = SkipSegment { start_ms: 0, end_ms: 9_000, kind: SkipKind::Intro };
        assert_eq!(answering(StatusCode::OK, body).await.segments(&v).await.unwrap(), [intro]);
        assert_eq!(answering(StatusCode::NOT_FOUND, "Not Found").await.segments(&v).await.unwrap(), []);
        let down = answering(StatusCode::INTERNAL_SERVER_ERROR, "").await.segments(&v).await;
        assert!(matches!(down, Err(SkipError::Status(500))), "{down:?}");
    }
}
