//! The OpenAPI 3.1 description of the native API, served at `GET /api/openapi.json` and
//! snapshotted in `docs/api/openapi.json` (the gate fails when the snapshot is stale).
//!
//! **Routes and their docs can't drift apart.** [`crate::router`] registers every documented
//! handler through `utoipa_axum::routes!`, which adds the axum route *and* its path item from the
//! handler's `#[utoipa::path]` in one call; a route registered any other way is visibly outside
//! the spec. DTO schemas derive `ToSchema` beside their serde derives, in chorus-wire (feature
//! `openapi`), where client-core reads the same definitions.
//!
//! **Ids are named schemas** (`TrackId`, `ArtistId`…), so the generated TypeScript client can
//! brand them and keep the compile-time separation the server has (see
//! `chorus_domain::openapi`).
//!
//! **Security.** Two schemes, either works: a device key (`Authorization: Bearer chk_…`) or the
//! browser's session cookie. Each operation lists the scope a device key needs as the role of its
//! `device_key` requirement (OpenAPI 3.1 allows roles on non-OAuth schemes). Sessions have every
//! first-party scope; `curate` and `admin` also need the user's role (an admin, or `curate` granted). `/stream` and `/cover` need none: their signed query string is the credential.
//!
//! **The WebSocket** can't be described as an operation beyond its upgrade; its message types
//! (`Push`, `ClientMsg`) are listed as components so the clients get them generated too.
//!
//! **Path-parameter enums** (`TargetKind`, `StarKind`, `LibraryEntity`) are listed as components
//! too: the derive collects schemas only from bodies, and a path `$ref` would dangle otherwise.

use chorus_domain::curation::LibraryEntity;
use chorus_domain::rating::{StarKind, TargetKind};
use chorus_wire::connect::ClientMsg;
use chorus_wire::sync::{Push, SumKind};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "chorus",
        description = "The native API of chorusd (self-hosted music). OpenSubsonic is served separately under `/rest`.",
        license(name = "AGPL-3.0-or-later", identifier = "AGPL-3.0-or-later"),
    ),
    modifiers(&SecuritySchemes),
    components(schemas(Push, ClientMsg, SumKind, TargetKind, StarKind, LibraryEntity)),
    tags(
        (name = "auth", description = "Who is calling; browser login; device pairing and the IdP device flow"),
        (name = "library", description = "Browse and search (read-only)"),
        (name = "media", description = "Signed stream and cover URLs (no headers needed)"),
        (name = "connect", description = "The shared play queue (Chorus Connect)"),
        (name = "sync", description = "Change cursors and the event socket"),
        (name = "scrobbles", description = "Raw play events from chorus clients, the listens they count, deleting listens, and managing how listen texts link to recordings"),
        (name = "likes", description = "Love or hate recordings; mirrored to ListenBrainz and Last.fm"),
        (name = "personal", description = "The caller's own album and artist stars, ratings and shuffle/radio exclusions"),
        (name = "curation", description = "Library-wide changes (scope `curate`: admins and users an admin granted it to): the review inbox, the journal and its undo, merges, scans"),
        (name = "discover", description = "Stream providers (YouTube Music, YouTube): search them through the server, and their health"),
        (name = "admin", description = "Server administration (admins only): background jobs, granting `curate`"),
    )
)]
#[derive(Debug)]
pub struct ApiDoc;

/// The two ways to authenticate (see the module docs).
#[derive(Debug)]
struct SecuritySchemes;

impl Modify for SecuritySchemes {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        let components = api.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "device_key",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("chk_…")
                    .description(Some("A device API key (`chorusd device add`). Its scopes limit what it may call."))
                    .build(),
            ),
        );
        // The secure name; plain-HTTP development servers use `chorus_session` instead.
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::with_description(
                crate::COOKIE_SECURE,
                "The browser session from `/auth/oidc/login`.",
            ))),
        );
    }
}
