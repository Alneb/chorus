//! chorus-providers: outside services behind capability traits.
//!
//! Traits: MetadataSource, ArtSource, LyricsSource, AcquireSource, SimilaritySource, ScrobbleSink,
//! ReleaseFeed, LibraryImport. One shared HttpClient (per-host rate limits, TTL cache, a real
//! User-Agent, every error classified with `chorus_domain::retry::RetryClass`). One crate per
//! service will split out of here as they grow. Built from milestone M2/M4.
