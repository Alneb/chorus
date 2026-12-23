# chorus docs

| To know | Read |
|---|---|
| how to run it | [DEPLOY](DEPLOY.md) |
| how it fits together | [ARCHITECTURE](ARCHITECTURE.md), then the [decisions](#decisions) |
| what is built, what comes next | [ROADMAP](ROADMAP.md), [GAPS](GAPS.md) (every missing thing, with an id) |
| how to change it | [CONTRIBUTING](CONTRIBUTING.md), [SECURITY](SECURITY.md) |
| whose work it uses | [CREDITS](CREDITS.md) |
| the first plan and its reasons | [PLAN](PLAN.md) |

## Design: how each part works

**Data:** [STORE](design/STORE.md) (the schema) · [IDENTITY](design/IDENTITY.md) (one song, many copies) ·
[METADATA](design/METADATA.md) · [CATALOGUE](design/CATALOGUE.md) (the prepared Spotify data) · [GENRES](design/GENRES.md) ·
[ARTIST-INFO](design/ARTIST-INFO.md) · [SERVICES](design/SERVICES.md) (who is asked outside, and who holds the keys) · [COVER-ART](design/COVER-ART.md) · [LYRICS](design/LYRICS.md) ·
[FINGERPRINTS](design/FINGERPRINTS.md) · [MANUAL-EDITS](design/MANUAL-EDITS.md) · [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md)

**Playing:** [CONNECT](design/CONNECT.md) (the queue, several devices) · [SHUFFLE](design/SHUFFLE.md) ·
[COPY-RULES](design/COPY-RULES.md) (which copy plays) · [DISCOVERY](design/DISCOVERY.md) (streams, search, suggestions) · [TASTE-MODEL](design/TASTE-MODEL.md) (the plan for a model of your taste) · [SEARCH](design/SEARCH.md)

**Listens:** [SCROBBLES](design/SCROBBLES.md) · [SINKS-IMPORTS](design/SINKS-IMPORTS.md) · [LISTEN-MERGE](design/LISTEN-MERGE.md)

**The API:** [API](design/API.md), with its parts [library](design/API-LIBRARY-MODEL.md), [per person](design/API-PER-USER.md),
[curation](design/API-CURATION.md), [admin](design/API-ADMIN.md) · [OPENAPI](design/OPENAPI.md) and the [contract](api/openapi.json) ·
[SYNC](design/SYNC.md) · [AUTH](design/AUTH.md) · [SEPARATE-LIBRARIES](design/SEPARATE-LIBRARIES.md) (a proposal) · [SETTINGS](design/SETTINGS.md) · [SUBSONIC](design/SUBSONIC.md) · [JELLYFIN](design/JELLYFIN.md) ·
[CAPABILITIES](design/CAPABILITIES.md) (every feature through every layer)

**The apps:** [WEB](design/WEB.md) · [APP](design/APP.md) (desktop and Android) · [ANDROID](design/ANDROID.md) (the Kotlin app) · [TUI](design/TUI.md) ·
[CLIENT-CORE](design/CLIENT-CORE.md) · [MIRROR](design/MIRROR.md) and the plan for [OFFLINE](design/OFFLINE.md) · [READ-AHEAD](design/READ-AHEAD.md) (short losses of the network aren't heard) · [SERVER-PAGE](design/SERVER-PAGE.md) ·
[STYLE](design/STYLE.md) · [DESIGN-UI](design/DESIGN-UI.md) (the first draft) · [ICON](design/ICON.md) · [PERF](design/PERF.md)

## Decisions
[0001 one binary, one SQLite file](adr/0001-modular-monolith-sqlite.md) · [0002 names](adr/0002-binary-names.md) ·
[0003 domain types](adr/0003-domain-types.md) · [0004 the tier is derived](adr/0004-tier-is-derived.md) ·
[0005 the scrobble hub](adr/0005-scrobble-hub.md) · [0006 sign-in](adr/0006-auth-oidc-gate.md) ·
[0007 one client core](adr/0007-client-core.md) · [0008 one writer](adr/0008-single-writer-pool-and-offline-sqlx.md)

## Reports (generated)
`docs/scripts` writes them, and the gate fails when the first two are wrong:
[STATUS](reports/STATUS.md) (the schema and the API, and who uses them) · [DEBT](reports/DEBT.md) · [LAYERS](reports/LAYERS.md) ·
[COMPLEXITY](reports/COMPLEXITY.md) · [COHESION](reports/COHESION.md) · [COUPLING](reports/COUPLING.md) ·
[DUPLICATES](reports/DUPLICATES.md) · [UNUSED](reports/UNUSED.md) · [GAPS-BURNDOWN](reports/GAPS-BURNDOWN.md).
What each script does is in its first lines.

## Background
- [research/](research/): what other projects do and what was measured, by subject. Number 08 measured a private library and isn't published.
- [history/](history/): finished work, as written then: refactors, audits, earlier plans. They explain why; the design pages say what is true now.

The maintainers' working notes are private. A page that cites a session or the owner restates what was decided.
