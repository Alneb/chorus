//! The port a stream's skip segments come from (G-256). A source (today
//! [`super::sponsorblock`]) implements [`SkipSource`]; [`super::guard::Guarded::with_skips`]
//! asks it alongside each YouTube resolve and caches the answer with the URL. The model and the
//! player's rule are [`chorus_domain::skip`].

use std::fmt;

use chorus_domain::skip::SkipSegment;
use chorus_domain::stream::VideoId;

use super::BoxFuture;
use crate::http::ProviderError;

/// Why a source's segments couldn't be had. Logged; the stream plays unskipped.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SkipError {
    #[error("{0}")]
    Transport(#[from] ProviderError),
    #[error("it answered {0}")]
    Status(u16),
    #[error("unexpected answer: {0}")]
    Shape(String),
}

/// Where a video's skip segments come from.
pub trait SkipSource: Send + Sync + fmt::Debug {
    /// The parts of `video` to skip, in the kinds the source was set up with.
    fn segments<'a>(&'a self, video: &'a VideoId) -> BoxFuture<'a, Result<Vec<SkipSegment>, SkipError>>;
}
