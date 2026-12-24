//! The port of services where people tag music with any word (Last.fm), asked by name
//! (docs/design/GENRES.md) [G-330]. What of it is a genre is not theirs to say. The same service tells whom the same
//! people play (docs/design/DISCOVERY.md, "Related artists") [G-181].

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;

use chorus_domain::source::Source;

use crate::lookup::SourceError;
use crate::neighbours::Liked;

/// What the question is about, as the library names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    Artist { artist: String },
    Album { artist: String, title: String },
    Song { artist: String, title: String },
}

/// Whether a service may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// This server has no key for it.
    NoKey,
    /// It refused the key lately.
    Resting,
    Ready,
}

/// The words, and how much each is used (100: the most).
pub type WordsFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<(String, u32)>, SourceError>> + Send + 'a>>;

/// Artists the same people play.
pub type LikedFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<Liked>, SourceError>> + Send + 'a>>;

pub trait PeoplesWords: Send + Sync + Debug {
    fn source(&self) -> Source;
    fn standing(&self) -> Standing;
    /// Nothing for what the service doesn't know. It keeps its own pace.
    fn words<'a>(&'a self, of: &'a Named) -> WordsFuture<'a>;
    /// Whom the people who play this artist play too, the nearest first: asked by the MusicBrainz id, and by the name,
    /// where there is a sure one, when the service doesn't know the id. Nobody by default.
    fn liked<'a>(&'a self, _mbid: &'a str, _name: Option<&'a str>) -> LikedFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
