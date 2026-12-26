//! Stream providers (phase B, docs/design/DISCOVERY.md §2–§4): which service a stream comes
//! from, the validated reference to it, what kind of row a provider returned, and the
//! extractor's health.
//!
//! Makes impossible:
//! * a stream reference whose id has the wrong shape (a URL where a video id belongs, so the
//!   sidecar could be made to fetch an arbitrary page): [`VideoId`], [`BrowseId`],
//!   [`SoundCloudTrackId`] and [`BandcampItemUrl`] only exist validated;
//! * a provider spelled one way in `copy.provider` and another in JSON: [`ProviderId`] is a
//!   [`wire_enum!`](crate::wire_enum) whose names are the schema's CHECK values;
//! * an extractor answer with warnings reported as healthy: [`ExtractorHealth::from_warnings`]
//!   classifies every line, and a degrading one can't be dropped on the way.
//!
//! [`StreamRef`] is the design's `ProviderRef` for streams. [`crate::provider::ProviderRef`] is
//! the older, wider "an entity in any outside service" type (Deezer, Discogs, Spotify ids);
//! [`StreamRef::to_provider_ref`] maps one onto the other.

use std::fmt;

use crate::audio::Codec;
use crate::provider::ProviderRef;

crate::wire_enum! {
    /// A service chorus streams from (`copy.provider` for remote copies). The order is the
    /// owner's preference when one song is on several (DISCOVERY.md Q3): YouTube Music, then
    /// Bandcamp, then a YouTube video, and last SoundCloud, where most of what has a known name is a stranger's
    /// (owner, 2026-12-26). Who posted a stream counts too ([`crate::stream_match::Poster`]).
    #[derive(PartialOrd, Ord)]
    pub enum ProviderId {
        YtMusic = "ytmusic",
        Bandcamp = "bandcamp",
        YouTube = "youtube",
        SoundCloud = "soundcloud",
    }
}

crate::wire_enum! {
    /// The named stages of an extractor update (DISCOVERY.md §5 step 9), as the update history
    /// logs them.
    pub enum UpdateStage {
        Check = "check",
        Download = "download",
        Verify = "verify",
        Install = "install",
        Canary = "canary",
        Swap = "swap",
        Watch = "watch",
        Rollback = "rollback",
        Prune = "prune",
        Hold = "hold",
        Release = "release",
    }
}

crate::wire_enum! {
    /// Where one installed extractor environment stands (`extractor_env.state`, DISCOVERY.md §5).
    /// The `current`/`previous` links on disk are what runs; the table mirrors them and keeps
    /// what the disk can't say (failed sets, the canary's verdict).
    pub enum ExtractorEnvState {
        /// Installed, its canary not passed yet.
        Candidate = "candidate",
        /// The running set (at most one row).
        Active = "active",
        /// The set a rollback goes back to.
        Previous = "previous",
        /// Failed its canary or was rolled back: not retried until a newer set exists.
        Failed = "failed",
        /// Pruned from the disk.
        Retired = "retired",
    }
}

impl ProviderId {
    /// A short human name for logs and notices.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::YtMusic => "YouTube Music",
            Self::YouTube => "YouTube",
            Self::SoundCloud => "SoundCloud",
            Self::Bandcamp => "Bandcamp",
        }
    }

    /// The codec its streams usually come in: what a new remote copy says
    /// before anything was fetched.
    pub const fn usual_codec(self) -> Codec {
        match self {
            Self::YtMusic | Self::YouTube => Codec::Opus,
            Self::SoundCloud => Codec::Aac,
            Self::Bandcamp => Codec::Mp3,
        }
    }

    /// What its streams are packed in, as a file name would end.
    pub const fn container(self) -> &'static str {
        match self {
            Self::YtMusic | Self::YouTube => "webm",
            Self::SoundCloud => "m4a",
            Self::Bandcamp => "mp3",
        }
    }

    /// The MIME type of [`Self::container`].
    pub const fn content_type(self) -> &'static str {
        match self {
            Self::YtMusic | Self::YouTube => "audio/webm",
            Self::SoundCloud => "audio/mp4",
            Self::Bandcamp => "audio/mpeg",
        }
    }
}

crate::wire_enum! {
    /// What a provider's row is. Tracks rank `Song` > `Upload` > `Video` as match evidence
    /// (DISCOVERY.md §9): a YouTube Music song row has an album and a duration, an upload is
    /// someone's file, a video may be a live take or a clip with an intro.
    pub enum RemoteKind {
        /// A YouTube Music song (an official audio track with album and duration).
        Song = "song",
        /// A video (a YouTube upload, or a YouTube Music music video).
        Video = "video",
        /// A SoundCloud or Bandcamp track: an artist's own upload.
        Upload = "upload",
        Album = "album",
        Artist = "artist",
    }
}

impl RemoteKind {
    /// Whether rows of this kind can be played (as opposed to opened).
    pub const fn is_playable(self) -> bool {
        match self {
            Self::Song | Self::Video | Self::Upload => true,
            Self::Album | Self::Artist => false,
        }
    }
}

crate::wire_enum! {
    /// What a playable row is (the playable part of [`RemoteKind`]).
    pub enum TrackKind {
        Song = "song",
        Video = "video",
        Upload = "upload",
    }
}

impl From<TrackKind> for RemoteKind {
    fn from(k: TrackKind) -> Self {
        match k {
            TrackKind::Song => Self::Song,
            TrackKind::Video => Self::Video,
            TrackKind::Upload => Self::Upload,
        }
    }
}

/// Why a reference was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RefError {
    #[error("not a YouTube video id (11 characters of A-Z a-z 0-9 _ -)")]
    VideoId,
    #[error("not a YouTube Music browse or channel id")]
    BrowseId,
    #[error("not a SoundCloud track id (a positive integer)")]
    SoundCloud,
    #[error("not the number of a SoundCloud album or user")]
    SoundCloudPage,
    #[error("not a Bandcamp track or album URL")]
    Bandcamp,
    #[error("not a stream (provider:id)")]
    Stream,
}

fn url_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// A DNS name with a dot in it, as public sites have. Not an IP address (whose last part is a number, `0x7f` too):
/// the server asks this host, and a number could be a machine beside it.
fn names_a_site(host: &str) -> bool {
    host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && host
            .trim_end_matches('.')
            .rsplit_once('.')
            .is_some_and(|(_, last)| last.starts_with(|c: char| c.is_ascii_alphabetic()))
}

/// A YouTube video id: exactly 11 characters of the URL-safe base64 alphabet. YouTube Music
/// songs are videos too, with the same ids.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct VideoId(String);

impl VideoId {
    pub fn parse(s: &str) -> Result<Self, RefError> {
        (s.len() == 11 && s.chars().all(url_safe)).then(|| Self(s.to_owned())).ok_or(RefError::VideoId)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A YouTube Music browse id (an album `MPREb_…`) or channel id (`UC…`): URL-safe characters,
/// 2 to 64 of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct BrowseId(String);

impl BrowseId {
    pub fn parse(s: &str) -> Result<Self, RefError> {
        ((2..=64).contains(&s.len()) && s.chars().all(url_safe)).then(|| Self(s.to_owned())).ok_or(RefError::BrowseId)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// SoundCloud's numeric track id (permalinks change on rename, the number
/// doesn't).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct SoundCloudTrackId(u64);

impl SoundCloudTrackId {
    pub fn parse(s: &str) -> Result<Self, RefError> {
        s.parse::<u64>().ok().filter(|n| *n > 0).map(Self).ok_or(RefError::SoundCloud)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

/// SoundCloud's number of an album (a playlist there) or of a user, kept as the text it is asked by.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct SoundCloudPageId(String);

impl SoundCloudPageId {
    pub fn parse(s: &str) -> Result<Self, RefError> {
        // One page has one name: no "+7" and no "007".
        SoundCloudTrackId::parse(s)
            .ok()
            .filter(|n| n.get().to_string() == s)
            .map(|_| Self(s.to_owned()))
            .ok_or(RefError::SoundCloudPage)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A Bandcamp item page: `https://<host>/track/<slug>` or `…/album/<slug>`. Bandcamp has no
/// stable numeric id on its public pages, so the URL is the key. Artists may use their own
/// domain, so the host is checked by shape (a DNS name), not against `bandcamp.com`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct BandcampItemUrl(String);

impl BandcampItemUrl {
    pub fn parse(s: &str) -> Result<Self, RefError> {
        let rest = s.strip_prefix("https://").ok_or(RefError::Bandcamp)?;
        let (host, path) = rest.split_once('/').ok_or(RefError::Bandcamp)?;
        let host_ok = names_a_site(host);
        let mut parts = path.split('/');
        let kind_ok = matches!(parts.next(), Some("track" | "album"));
        let slug_ok = parts.next().is_some_and(|slug| !slug.is_empty() && slug.chars().all(url_safe));
        (host_ok && kind_ok && slug_ok && parts.next().is_none()).then(|| Self(s.to_owned())).ok_or(RefError::Bandcamp)
    }

    /// A track page only (a stream).
    pub fn parse_track(s: &str) -> Result<Self, RefError> {
        Self::parse(s).ok().filter(|u| u.kind() == BandcampItem::Track).ok_or(RefError::Bandcamp)
    }

    /// An album page only.
    pub fn parse_album(s: &str) -> Result<Self, RefError> {
        Self::parse(s).ok().filter(|u| u.kind() == BandcampItem::Album).ok_or(RefError::Bandcamp)
    }

    pub fn kind(&self) -> BandcampItem {
        if self.0.split('/').nth(3) == Some("track") { BandcampItem::Track } else { BandcampItem::Album }
    }

    /// `https://<host>`: the artist's page, where relative track links resolve.
    pub fn root(&self) -> &str {
        let end = self.0["https://".len()..].find('/').map_or(self.0.len(), |i| i + "https://".len());
        &self.0[..end]
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a Bandcamp item page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BandcampItem {
    Track,
    Album,
}

/// A Bandcamp artist (band or label) page: `https://<host>`, no path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct BandcampBandUrl(String);

impl BandcampBandUrl {
    pub fn parse(s: &str) -> Result<Self, RefError> {
        let host = s.strip_prefix("https://").ok_or(RefError::Bandcamp)?.trim_end_matches('/');
        names_a_site(host).then(|| Self(format!("https://{host}"))).ok_or(RefError::Bandcamp)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A playable stream at one provider: the provider and its validated id, in one value.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StreamRef {
    YtMusic(VideoId),
    YouTube(VideoId),
    SoundCloud(SoundCloudTrackId),
    Bandcamp(BandcampItemUrl),
}

impl StreamRef {
    /// The YouTube video this is, on either of its sites.
    pub const fn video(&self) -> Option<&VideoId> {
        match self {
            Self::YtMusic(v) | Self::YouTube(v) => Some(v),
            Self::SoundCloud(_) | Self::Bandcamp(_) => None,
        }
    }

    /// Parse the `copy.provider_ref` text of a provider.
    pub fn parse(provider: ProviderId, s: &str) -> Result<Self, RefError> {
        Ok(match provider {
            ProviderId::YtMusic => Self::YtMusic(VideoId::parse(s)?),
            ProviderId::YouTube => Self::YouTube(VideoId::parse(s)?),
            ProviderId::SoundCloud => Self::SoundCloud(SoundCloudTrackId::parse(s)?),
            ProviderId::Bandcamp => Self::Bandcamp(BandcampItemUrl::parse_track(s)?),
        })
    }

    pub const fn provider(&self) -> ProviderId {
        match self {
            Self::YtMusic(_) => ProviderId::YtMusic,
            Self::YouTube(_) => ProviderId::YouTube,
            Self::SoundCloud(_) => ProviderId::SoundCloud,
            Self::Bandcamp(_) => ProviderId::Bandcamp,
        }
    }

    /// The id as stored in `copy.provider_ref` (the inverse of [`Self::parse`]).
    pub fn key(&self) -> String {
        match self {
            Self::YtMusic(v) | Self::YouTube(v) => v.as_str().to_owned(),
            Self::SoundCloud(n) => n.get().to_string(),
            Self::Bandcamp(u) => u.as_str().to_owned(),
        }
    }

    /// The public page of the stream (the location line of a remote `.m3u8` entry, §14), when
    /// it can be built from the id alone. A SoundCloud track id has no public URL of its own.
    pub fn web_url(&self) -> Option<String> {
        match self {
            Self::YtMusic(v) => Some(format!("https://music.youtube.com/watch?v={}", v.as_str())),
            Self::YouTube(v) => Some(format!("https://www.youtube.com/watch?v={}", v.as_str())),
            Self::SoundCloud(_) => None,
            Self::Bandcamp(u) => Some(u.as_str().to_owned()),
        }
    }

    /// A URL that names the stream in a playlist file (§14): its public page, or SoundCloud's API
    /// URL of the track (no page is known from the id; yt-dlp and mpv open both). [`Self::from_url`]
    /// reads every one back, except a Bandcamp artist's own domain.
    pub fn location(&self) -> String {
        match self {
            Self::SoundCloud(n) => format!("{SOUNDCLOUD_TRACKS}{}", n.get()),
            Self::YtMusic(_) | Self::YouTube(_) | Self::Bandcamp(_) => self.web_url().unwrap_or_default(),
        }
    }

    /// The stream a provider URL names, by its shape. `None` for anything else: a page that isn't
    /// one track, SoundCloud's permalinks (they don't hold the id), and Bandcamp's `/track/` pages
    /// on an artist's own domain (Spotify's URLs look the same; `remote=` names those).
    pub fn from_url(url: &str) -> Option<Self> {
        if let Some(id) = url.strip_prefix(SOUNDCLOUD_TRACKS) {
            return SoundCloudTrackId::parse(id).ok().map(Self::SoundCloud);
        }
        let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
        let (host, path) = rest.split_once('/')?;
        let host = host.to_ascii_lowercase();
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let query = query.split('#').next().unwrap_or_default();
        let watched = || query.split('&').find_map(|p| p.strip_prefix("v="));
        match host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host) {
            "music.youtube.com" if path == "watch" => VideoId::parse(watched()?).ok().map(Self::YtMusic),
            "youtube.com" if path == "watch" => VideoId::parse(watched()?).ok().map(Self::YouTube),
            "youtube.com" => VideoId::parse(path.strip_prefix("shorts/")?).ok().map(Self::YouTube),
            "youtu.be" => VideoId::parse(path).ok().map(Self::YouTube),
            h if h.ends_with(".bandcamp.com") => {
                BandcampItemUrl::parse_track(&format!("https://{h}/{path}")).ok().map(Self::Bandcamp)
            }
            _ => None,
        }
    }

    /// The same stream as the general outside-service reference.
    pub fn to_provider_ref(&self) -> ProviderRef {
        match self {
            Self::YtMusic(v) | Self::YouTube(v) => ProviderRef::YtmVideo(v.as_str().to_owned()),
            Self::SoundCloud(n) => ProviderRef::SoundCloudUrl(format!("soundcloud:tracks:{}", n.get())),
            Self::Bandcamp(u) => ProviderRef::BandcampUrl(u.as_str().to_owned()),
        }
    }
}

/// SoundCloud's API URL of a track, before its id.
const SOUNDCLOUD_TRACKS: &str = "https://api.soundcloud.com/tracks/";

impl std::str::FromStr for StreamRef {
    type Err = RefError;

    /// The inverse of `Display` (`provider:key`).
    fn from_str(s: &str) -> Result<Self, RefError> {
        let (provider, key) = s.split_once(':').ok_or(RefError::Stream)?;
        Self::parse(ProviderId::parse(provider).ok_or(RefError::Stream)?, key)
    }
}

impl fmt::Display for StreamRef {
    /// `provider:key`, the spelling of the `remote=` key in playlist files (§14).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.provider(), self.key())
    }
}

/// A page at a provider: a YouTube Music browse id, SoundCloud's number, or a Bandcamp page of kind `B`
/// (an album page, a band page). [`AlbumRef`] and [`ArtistRef`] are its two uses.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PageRef<B> {
    YtMusic(BrowseId),
    SoundCloud(SoundCloudPageId),
    Bandcamp(B),
}

/// The Bandcamp page kinds a [`PageRef`] can hold.
pub trait BandcampPage: Sized {
    fn parse_page(s: &str) -> Result<Self, RefError>;
    fn page_str(&self) -> &str;
}

impl BandcampPage for BandcampItemUrl {
    fn parse_page(s: &str) -> Result<Self, RefError> {
        Self::parse_album(s)
    }
    fn page_str(&self) -> &str {
        self.as_str()
    }
}

impl BandcampPage for BandcampBandUrl {
    fn parse_page(s: &str) -> Result<Self, RefError> {
        Self::parse(s)
    }
    fn page_str(&self) -> &str {
        self.as_str()
    }
}

impl<B: BandcampPage> PageRef<B> {
    pub const fn provider(&self) -> ProviderId {
        match self {
            Self::YtMusic(_) => ProviderId::YtMusic,
            Self::SoundCloud(_) => ProviderId::SoundCloud,
            Self::Bandcamp(_) => ProviderId::Bandcamp,
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Self::YtMusic(b) => b.as_str(),
            Self::SoundCloud(n) => n.as_str(),
            Self::Bandcamp(u) => u.page_str(),
        }
    }

    pub fn parse(provider: ProviderId, s: &str) -> Result<Self, RefError> {
        match provider {
            ProviderId::YtMusic => Ok(Self::YtMusic(BrowseId::parse(s)?)),
            ProviderId::Bandcamp => Ok(Self::Bandcamp(B::parse_page(s)?)),
            ProviderId::SoundCloud => Ok(Self::SoundCloud(SoundCloudPageId::parse(s)?)),
            ProviderId::YouTube => Err(RefError::BrowseId),
        }
    }
}

/// An album (or EP, single) page at a provider.
pub type AlbumRef = PageRef<BandcampItemUrl>;

/// The playlist an address at YouTube or YouTube Music names, which is read there as an album is. What a person likes and
/// watches later is nobody else's to read, and a mix is made anew for whoever opens it: neither is one.
pub fn playlist_at(url: &str) -> Option<AlbumRef> {
    let url = url.trim();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (at, query) = rest.split('#').next()?.split_once('?')?;
    let host = at.split('/').next()?.to_ascii_lowercase();
    if host != "youtu.be" && host != "youtube.com" && !host.ends_with(".youtube.com") {
        return None;
    }
    let id = query.split('&').find_map(|p| p.strip_prefix("list="))?;
    let kept = ["PL", "FL", "UU", "OLAK5uy_", "RDCLAK"].iter().any(|start| id.starts_with(start));
    kept.then(|| AlbumRef::parse(ProviderId::YtMusic, id).ok()).flatten()
}

/// An artist page at a provider (a YouTube Music channel, a SoundCloud user, a Bandcamp band or label page).
pub type ArtistRef = PageRef<BandcampBandUrl>;

/// Whether this is a link and not words to look for: a web address, or Spotify's own form (`spotify:track:…`).
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    let of_spotify = |rest: &str| rest.contains(':') && !rest.contains(char::is_whitespace);
    text.starts_with("https://") || text.starts_with("http://") || text.strip_prefix("spotify:").is_some_and(of_spotify)
}

/// What a remote row points at. The row's kind follows from it, so a "song" pointing at an
/// album page can't be built.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RemoteRef {
    Track { stream: StreamRef, kind: TrackKind },
    Album(AlbumRef),
    Artist(ArtistRef),
}

impl RemoteRef {
    /// The song, album or artist a provider's web address names, by its shape; `None` as for [`StreamRef::from_url`],
    /// and for lists that are no album.
    pub fn from_url(url: &str) -> Option<Self> {
        let url = url.trim();
        if let Some(stream) = StreamRef::from_url(url) {
            let kind = match stream {
                StreamRef::YtMusic(_) => TrackKind::Song,
                StreamRef::YouTube(_) => TrackKind::Video,
                StreamRef::SoundCloud(_) | StreamRef::Bandcamp(_) => TrackKind::Upload,
            };
            return Some(Self::Track { stream, kind });
        }
        let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, path) = (host.to_ascii_lowercase(), path.trim_end_matches('/'));
        if host == "music.youtube.com" {
            return match path.split_once('/')? {
                ("browse", id) => AlbumRef::parse(ProviderId::YtMusic, id).ok().map(Self::Album),
                ("channel", id) => ArtistRef::parse(ProviderId::YtMusic, id).ok().map(Self::Artist),
                _ => None,
            };
        }
        if !host.ends_with(".bandcamp.com") {
            return None;
        }
        if path.is_empty() || path == "music" {
            return ArtistRef::parse(ProviderId::Bandcamp, &format!("https://{host}")).ok().map(Self::Artist);
        }
        BandcampItemUrl::parse_album(&format!("https://{host}/{path}")).ok().map(|u| Self::Album(AlbumRef::Bandcamp(u)))
    }

    pub fn kind(&self) -> RemoteKind {
        match self {
            Self::Track { kind, .. } => (*kind).into(),
            Self::Album(_) => RemoteKind::Album,
            Self::Artist(_) => RemoteKind::Artist,
        }
    }

    pub const fn provider(&self) -> ProviderId {
        match self {
            Self::Track { stream, .. } => stream.provider(),
            Self::Album(a) => a.provider(),
            Self::Artist(a) => a.provider(),
        }
    }

    /// The provider's id text (a video id, a browse id, a URL).
    pub fn key(&self) -> String {
        match self {
            Self::Track { stream, .. } => stream.key(),
            Self::Album(a) => a.key().to_owned(),
            Self::Artist(a) => a.key().to_owned(),
        }
    }
}

// ---- extractor health ----

crate::wire_enum! {
    /// How bad one extractor warning line is.
    pub enum WarningClass {
        /// The extractor worked around a failure (a solver error, a fallback client, missing
        /// formats): the answer may still be right, but the next one may not be.
        Degrading = "degrading",
        /// Noise that says nothing about breakage.
        Benign = "benign",
    }
}

/// Words that mark a warning as a symptom of breakage. Shape-based on purpose (no list of
/// known messages): yt-dlp rewords its warnings between releases, the symptoms stay.
const DEGRADING_WORDS: &[&str] = &[
    "fail",
    "unable",
    "falling back",
    "fallback",
    "missing",
    "not available",
    "challenge",
    "signature",
    "nsig",
    "n sig",
    "deprecated",
    "unsupported",
    "po token",
    "js runtime",
    "javascript",
    "only images",
    "some formats",
    "error",
];

/// Classify one warning line (yt-dlp's `WARNING: [youtube] …` or an `ERROR: …` line).
pub fn classify_warning(line: &str) -> WarningClass {
    let lower = line.to_lowercase();
    if lower.starts_with("error") || DEGRADING_WORDS.iter().any(|w| lower.contains(w)) {
        WarningClass::Degrading
    } else {
        WarningClass::Benign
    }
}

/// The extractor's health, as the supervisor and the canary see it (DISCOVERY.md §2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum ExtractorHealth {
    /// Answers come back with no degrading warnings.
    Ok,
    /// Answers come back, but with degrading warnings (the measured silent failure: exit 0,
    /// warnings only). The updater runs at once.
    Degraded { warnings: Vec<String> },
    /// The extractor can't answer (it won't start, its answers fail as `extractor` errors).
    Broken { error: String },
}

impl ExtractorHealth {
    /// The health one answer's warning lines show: `Degraded` with the degrading lines, `Ok`
    /// when there are none.
    pub fn from_warnings<S: AsRef<str>>(lines: &[S]) -> Self {
        let warnings: Vec<String> = lines
            .iter()
            .map(AsRef::as_ref)
            .filter(|l| classify_warning(l) == WarningClass::Degrading)
            .map(str::to_owned)
            .collect();
        if warnings.is_empty() { Self::Ok } else { Self::Degraded { warnings } }
    }

    /// Short name for logs.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Degraded { .. } => "degraded",
            Self::Broken { .. } => "broken",
        }
    }

    /// Worse of two readings (`Broken` > `Degraded` > `Ok`); equal ranks keep `self`.
    #[must_use]
    pub fn worst(self, other: Self) -> Self {
        const fn rank(h: &ExtractorHealth) -> u8 {
            match h {
                ExtractorHealth::Ok => 0,
                ExtractorHealth::Degraded { .. } => 1,
                ExtractorHealth::Broken { .. } => 2,
            }
        }
        if rank(&other) > rank(&self) { other } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bandcamp_address_names_a_site_and_never_a_machine_by_number() {
        for ok in ["https://kaimoreno.bandcamp.com/track/x", "https://music.example.xn--p1ai/track/x"] {
            assert!(BandcampItemUrl::parse(ok).is_ok(), "{ok}");
        }
        for no in ["127.0.0.1", "192.168.1.10", "0x7f.0.0.0x1", "127.1", "10.0.0.1.", "localhost", "a.b:80", "u@a.com"]
        {
            assert!(BandcampItemUrl::parse(&format!("https://{no}/track/x")).is_err(), "{no}");
            assert!(BandcampBandUrl::parse(&format!("https://{no}")).is_err(), "{no}");
        }
    }

    #[test]
    fn provider_names_are_the_schema_check_values() {
        let names: Vec<_> = ProviderId::ALL.iter().map(|p| p.as_str()).collect();
        assert_eq!(names, ["ytmusic", "bandcamp", "youtube", "soundcloud"]);
        // The owner's order (Q3) is the enum order.
        assert!(ProviderId::Bandcamp < ProviderId::YouTube && ProviderId::YouTube < ProviderId::SoundCloud);
    }

    #[test]
    fn ids_are_validated_by_shape() {
        assert!(VideoId::parse("4IJI6soiQhI").is_ok());
        assert!(VideoId::parse("-UAm_4HI3qY").is_ok());
        for bad in ["", "4IJI6soiQh", "4IJI6soiQhI1", "https://x.y", "4IJI6soi/hI", "4IJI6soiQh "] {
            assert_eq!(VideoId::parse(bad), Err(RefError::VideoId), "{bad:?}");
        }
        assert!(BrowseId::parse("MPREb_yXhSI4FCUo6").is_ok());
        assert!(BrowseId::parse("../etc").is_err());
        assert!(SoundCloudTrackId::parse("123").is_ok());
        assert!(SoundCloudTrackId::parse("0").is_err() && SoundCloudTrackId::parse("-3").is_err());
        assert!(BandcampItemUrl::parse("https://artist.bandcamp.com/track/a-song").is_ok());
        assert!(BandcampItemUrl::parse("https://music.example.org/album/an_album-2").is_ok());
        for bad in [
            "http://artist.bandcamp.com/track/a",
            "https://artist.bandcamp.com/merch/a",
            "https://artist.bandcamp.com/track/",
            "https://artist.bandcamp.com/track/a/b",
            "https://a b.com/track/x",
            "https://localhost/track/x",
        ] {
            assert!(BandcampItemUrl::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bandcamp_pages_are_told_apart() {
        let t = BandcampItemUrl::parse("https://artist.bandcamp.com/track/a-song").unwrap();
        assert_eq!((t.kind(), t.root()), (BandcampItem::Track, "https://artist.bandcamp.com"));
        assert!(
            StreamRef::parse(ProviderId::Bandcamp, "https://a.bandcamp.com/album/b").is_err(),
            "an album is no stream"
        );
        assert!(AlbumRef::parse(ProviderId::Bandcamp, "https://a.bandcamp.com/album/b").is_ok());
        assert!(AlbumRef::parse(ProviderId::Bandcamp, "https://a.bandcamp.com/track/b").is_err());
        assert_eq!(BandcampBandUrl::parse("https://a.bandcamp.com/").unwrap().as_str(), "https://a.bandcamp.com");
        assert!(BandcampBandUrl::parse("http://a.bandcamp.com").is_err());
        assert!(BandcampBandUrl::parse("https://a.bandcamp.com/music").is_err());
    }

    #[test]
    fn soundclouds_pages_are_named_by_their_number() {
        let album = AlbumRef::parse(ProviderId::SoundCloud, "317235628").unwrap();
        assert_eq!((album.provider(), album.key()), (ProviderId::SoundCloud, "317235628"));
        assert_eq!(ArtistRef::parse(ProviderId::SoundCloud, "475471").unwrap().key(), "475471");
        for bad in ["", "0", "-3", "+7", "007", "MPREb_1", "https://soundcloud.com/x"] {
            assert_eq!(AlbumRef::parse(ProviderId::SoundCloud, bad), Err(RefError::SoundCloudPage), "{bad}");
        }
        assert!(AlbumRef::parse(ProviderId::YouTube, "317235628").is_err(), "a video site has no album pages");
    }

    #[test]
    fn stream_refs_round_trip_through_their_key() {
        let refs = [
            StreamRef::YtMusic(VideoId::parse("4IJI6soiQhI").unwrap()),
            StreamRef::YouTube(VideoId::parse("tIOBLlehkpA").unwrap()),
            StreamRef::SoundCloud(SoundCloudTrackId::parse("42").unwrap()),
            StreamRef::Bandcamp(BandcampItemUrl::parse("https://a.bandcamp.com/track/b").unwrap()),
        ];
        for r in refs {
            assert_eq!(StreamRef::parse(r.provider(), &r.key()).unwrap(), r);
            assert_eq!(r.to_string().parse::<StreamRef>().unwrap(), r);
            assert_eq!(StreamRef::from_url(&r.location()), Some(r));
        }
        let r = StreamRef::YtMusic(VideoId::parse("4IJI6soiQhI").unwrap());
        assert_eq!(r.to_string(), "ytmusic:4IJI6soiQhI");
        assert_eq!(r.web_url().unwrap(), "https://music.youtube.com/watch?v=4IJI6soiQhI");
        assert!(r.to_provider_ref().is_playable());
    }

    #[test]
    fn a_playlist_is_known_by_its_address() {
        for (url, id) in [
            ("https://www.youtube.com/playlist?list=PLabc_1", Some("PLabc_1")),
            (" https://music.youtube.com/playlist?list=PLabc_1&si=x9 ", Some("PLabc_1")),
            ("https://youtube.com/watch?v=4IJI6soiQhI&list=PLabc_1#t=3", Some("PLabc_1")),
            ("https://youtu.be/4IJI6soiQhI?list=PLabc_1", Some("PLabc_1")),
            ("https://music.youtube.com/playlist?list=LM", None),
            ("https://www.youtube.com/watch?v=4IJI6soiQhI&list=RD4IJI6soiQhI", None),
            ("https://www.youtube.com/watch?v=4IJI6soiQhI", None),
            ("https://youtube.com.example.org/playlist?list=PLabc_1", None),
            ("https://open.spotify.com/playlist/37i9dQZF1DX", None),
            ("PLabc_1", None),
        ] {
            assert_eq!(playlist_at(url).as_ref().map(AlbumRef::key), id, "{url}");
        }
    }

    #[test]
    fn provider_urls_are_recognised_by_shape() {
        let yt = StreamRef::YouTube(VideoId::parse("tIOBLlehkpA").unwrap());
        for url in [
            "https://www.youtube.com/watch?v=tIOBLlehkpA&t=30s",
            "http://m.youtube.com/watch?list=PL1&v=tIOBLlehkpA#x",
            "https://youtu.be/tIOBLlehkpA?si=abc",
            "https://youtube.com/shorts/tIOBLlehkpA",
        ] {
            assert_eq!(StreamRef::from_url(url).as_ref(), Some(&yt), "{url}");
        }
        assert!(StreamRef::from_url("https://a.bandcamp.com/track/b?from=x").is_some());
        for url in [
            "https://www.youtube.com/playlist?list=PL1",
            "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC",
            "https://soundcloud.com/a/b",
            "https://a.bandcamp.com/album/b",
            "Sync/a.opus",
            "ytmusic:tIOBLlehkpA",
        ] {
            assert_eq!(StreamRef::from_url(url), None, "{url}");
        }
        assert!("mixcloud:x".parse::<StreamRef>().is_err() && "tIOBLlehkpA".parse::<StreamRef>().is_err());
    }

    #[test]
    fn a_link_is_told_from_words() {
        for link in [" https://a.bandcamp.com/track/b", "http://x", "spotify:track:4uLU6hMCjMI75M1A2tKUQC"] {
            assert!(is_link(link), "{link}");
        }
        for words in ["say https://", "http", "spotify", "spotify: a session: live"] {
            assert!(!is_link(words), "{words}");
        }
    }

    #[test]
    fn a_link_names_a_song_an_album_or_an_artist() {
        let of = |url: &str| RemoteRef::from_url(url).map(|r| (r.provider(), r.kind()));
        let (ytm, yt, bc) = (ProviderId::YtMusic, ProviderId::YouTube, ProviderId::Bandcamp);
        for (url, want) in [
            (" https://music.youtube.com/watch?v=4IJI6soiQhI&si=x\n", Some((ytm, RemoteKind::Song))),
            ("https://youtu.be/tIOBLlehkpA?si=abc", Some((yt, RemoteKind::Video))),
            ("https://music.youtube.com/browse/MPREb_yXhSI4FCUo6", Some((ytm, RemoteKind::Album))),
            ("https://a.bandcamp.com/track/b?from=x", Some((bc, RemoteKind::Upload))),
            ("https://a.bandcamp.com/album/b?from=x", Some((bc, RemoteKind::Album))),
            ("https://a.bandcamp.com/", Some((bc, RemoteKind::Artist))),
            ("https://a.bandcamp.com/merch", None),
            ("https://music.youtube.com/playlist?list=PL1", None),
            ("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC", None),
            ("https://evil.example/watch?v=tIOBLlehkpA", None),
            ("karma police", None),
        ] {
            assert_eq!(of(url), want, "{url}");
        }
    }

    #[test]
    fn warnings_are_classified_by_shape() {
        // The silent failure, as measured.
        let lines = [
            "WARNING: [youtube] abc: n challenge solving failed: a.addOnDisposeCallback is not a function",
            "WARNING: [youtube] abc: Some formats may be missing",
            "WARNING: [youtube] Falling back to generic n function search",
            "ERROR: [youtube] abc: Video unavailable",
        ];
        for l in lines {
            assert_eq!(classify_warning(l), WarningClass::Degrading, "{l}");
        }
        assert_eq!(classify_warning("WARNING: [youtube] abc: Downloading webpage"), WarningClass::Benign);
        assert_eq!(ExtractorHealth::from_warnings::<&str>(&[]), ExtractorHealth::Ok);
        let h = ExtractorHealth::from_warnings(&["WARNING: x", lines[0]]);
        assert_eq!(h, ExtractorHealth::Degraded { warnings: vec![lines[0].to_owned()] });
        assert_eq!(h.clone().worst(ExtractorHealth::Ok), h);
        assert_eq!(ExtractorHealth::Ok.worst(ExtractorHealth::Broken { error: "x".into() }).label(), "broken");
    }
}
