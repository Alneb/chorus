# chorus documentation

## Use chorus
| Page | What it covers |
|---|---|
| [Getting started](guide/GETTING-STARTED.md) | The first sign-in, music folders, your phone, importing your history |
| [Your library](guide/LIBRARY.md) | Albums, artists, songs, playlists and search |
| [Playing music](guide/PLAYING.md) | The queue, shuffle, radio, lyrics, several devices, sound and themes |
| [Downloads and offline use](guide/DOWNLOADS-AND-OFFLINE.md) | Keeping music on the server and on the phone |
| [History and scrobbling](guide/HISTORY-AND-SCROBBLING.md) | Statistics, ListenBrainz, Last.fm and imports |
| [Keeping it tidy](guide/KEEPING-IT-TIDY.md) | Missing songs, corrections, tags and files |
| [People](guide/PEOPLE.md) | Accounts, administrators and guests |
| [Other apps](guide/OTHER-APPS.md) | OpenSubsonic and Jellyfin players |
| [Troubleshooting](guide/TROUBLESHOOTING.md) | What to check when something doesn't work |

## Run chorus
| Page | What it covers |
|---|---|
| [Deployment](DEPLOY.md) | Installing, every option, reverse proxies, sign-in, backups and updates |
| [Security](SECURITY.md) | Reporting a vulnerability, and the security model |
| [Known limitations](GAPS.md) | What is missing or unfinished |
| [Roadmap](ROADMAP.md) | What comes next |

## Connect to chorus
| Page | What it covers |
|---|---|
| [API overview](design/API.md) | Conventions, with the parts [library](design/API-LIBRARY-MODEL.md), [per person](design/API-PER-USER.md), [curation](design/API-CURATION.md) and [administration](design/API-ADMIN.md) |
| [OpenAPI description](api/openapi.json) | Every operation, machine-readable; [how it is made](design/OPENAPI.md) |
| [OpenSubsonic](design/SUBSONIC.md), [Jellyfin](design/JELLYFIN.md) | What each compatible API supports |
| [Sync](design/SYNC.md) | How a client keeps a copy up to date |

## Work on chorus
Start with [Contributing](CONTRIBUTING.md) and the [Architecture](ARCHITECTURE.md).

**Data and matching:** [Store](design/STORE.md) · [Identity](design/IDENTITY.md) · [Metadata](design/METADATA.md) ·
[Catalogue](design/CATALOGUE.md) · [Services](design/SERVICES.md) · [Genres](design/GENRES.md) · [Artist information](design/ARTIST-INFO.md) ·
[Cover art](design/COVER-ART.md) · [Lyrics](design/LYRICS.md) · [Fingerprints](design/FINGERPRINTS.md) ·
[Manual edits](design/MANUAL-EDITS.md) · [Tags and files](design/TAGS-AND-RENAMER.md)

**Playback and discovery:** [Connect](design/CONNECT.md) · [Shuffle](design/SHUFFLE.md) · [Which copy plays](design/COPY-RULES.md) ·
[Reading ahead](design/READ-AHEAD.md) · [Discovery and streaming](design/DISCOVERY.md) · [One's music as a map](design/TASTE-MAP.md) · [Search](design/SEARCH.md) ·
[Lookups from clients](design/CLIENT-LOOKUPS.md) · [Radio](design/RADIO.md) · [Taste model](design/TASTE-MODEL.md) (planned)

**Accounts, listens and settings:** [Sign-in](design/AUTH.md) · [Guests](design/GUESTS.md) · [Separate libraries](design/LIBRARIES.md) · [Settings](design/SETTINGS.md) ·
[Scrobbles](design/SCROBBLES.md) · [Services and imports](design/SINKS-IMPORTS.md) · [Merging listens](design/LISTEN-MERGE.md)

**Apps:** [Client core](design/CLIENT-CORE.md) · [Local copy and offline](design/MIRROR.md) · [Web](design/WEB.md) · [Android](design/ANDROID.md) ·
[Desktop](design/APP.md) · [Terminal](design/TUI.md) · [Server page](design/SERVER-PAGE.md) · [Style](design/STYLE.md) · [Icon](design/ICON.md) ·
[Features by layer](design/CAPABILITIES.md) · [Performance](design/PERF.md)

**Decisions:** [one binary, one SQLite file](adr/0001-modular-monolith-sqlite.md) · [names](adr/0002-binary-names.md) ·
[domain types](adr/0003-domain-types.md) · [quality tiers are derived](adr/0004-tier-is-derived.md) · [the scrobble hub](adr/0005-scrobble-hub.md) ·
[sign-in](adr/0006-auth-oidc-gate.md) · [one client core](adr/0007-client-core.md) · [one writer](adr/0008-single-writer-pool-and-offline-sqlx.md)

**Generated reports:** [Status](reports/STATUS.md) · [Technical debt](reports/DEBT.md) · [Layers](reports/LAYERS.md) ·
[Complexity](reports/COMPLEXITY.md) · [Cohesion](reports/COHESION.md) · [Coupling](reports/COUPLING.md) · [Duplicates](reports/DUPLICATES.md) ·
[Unused code](reports/UNUSED.md) · [Android parity](reports/ANDROID-PARITY.md) · [Progress on limitations](reports/GAPS-BURNDOWN.md)

[Credits](CREDITS.md): the projects and data chorus builds on.
