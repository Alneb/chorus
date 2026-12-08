//! Authorisation scopes, as values and as types.
//!
//! Every chorus token carries a set of [`Scope`]s. On the server, each route's extractor is
//! parameterised by a type implementing [`RequiredScope`] (`Authed<StreamScope>` in chorus-auth),
//! so a handler without a scope requirement does not compile: no route is public by accident.
//! Third-party keys get narrow scopes: a Subsonic app gets `Library + Stream + Playlists +
//! Scrobble`, a scrobbler gets only `Scrobble`, the Atlas plugin only `Capture`.

crate::wire_enum! {
    /// One permission. Wire names are stored with each device's credentials.
    #[derive(PartialOrd, Ord)]
    pub enum Scope {
        /// Browse and search the library.
        Library = "library",
        /// Fetch audio and cover art.
        Stream = "stream",
        /// Create and edit playlists, likes, the play queue.
        Playlists = "playlists",
        /// Submit play events and listens.
        Scrobble = "scrobble",
        /// Create acquisition requests (captures, downloads).
        Capture = "capture",
        /// Triage and curation: identify, approve, tag, place.
        Curate = "curate",
        /// Server settings, users, devices and keys.
        Admin = "admin",
    }
}

/// A scope required by a route, as a type.
pub trait RequiredScope {
    const SCOPE: Scope;
}

macro_rules! scope_types {
    ($($ty:ident => $v:ident),* $(,)?) => {$(
        #[doc = concat!("Type-level form of [`Scope::", stringify!($v), "`].")]
        #[derive(Debug, Clone, Copy)]
        pub enum $ty {}
        impl RequiredScope for $ty {
            const SCOPE: Scope = Scope::$v;
        }
    )*};
}

scope_types! {
    LibraryScope => Library,
    StreamScope => Stream,
    PlaylistsScope => Playlists,
    ScrobbleScope => Scrobble,
    CaptureScope => Capture,
    CurateScope => Curate,
    AdminScope => Admin,
}

/// Preset scope sets for the kinds of credential chorus issues.
pub mod presets {
    use super::Scope;

    /// A first-party chorus client (TUI, desktop, phone) of a regular user.
    pub const FIRST_PARTY: &[Scope] =
        &[Scope::Library, Scope::Stream, Scope::Playlists, Scope::Scrobble, Scope::Capture, Scope::Curate];
    /// A third-party OpenSubsonic app.
    pub const SUBSONIC_APP: &[Scope] = &[Scope::Library, Scope::Stream, Scope::Playlists, Scope::Scrobble];
    /// A scrobbler posting to the ListenBrainz-compatible endpoint.
    pub const SCROBBLER: &[Scope] = &[Scope::Scrobble];
    /// The Atlas capture plugin.
    pub const CAPTURE: &[Scope] = &[Scope::Capture];
}
