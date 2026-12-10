# chorus docs index

**Start here:** [PLAN.md](PLAN.md) (what and in which order) → [ARCHITECTURE.md](ARCHITECTURE.md) (how and why) → [adr/](adr/).
- [ROADMAP.md](ROADMAP.md): the working order from session 005 on: phases A (base schema) → B (discovery) → C (TUI) → D (web) → E (clean and complete: M4 + M5 with the learned scorer), what each ends with, and what is still open.

## Plan and architecture
- [PLAN.md](PLAN.md) — the merged plan (v1–v4): experiences E1–E9, scrobbles, server architecture, client-core, radio, auth, clients, design, integrations, milestones M0–M14, verification, open questions, plus §13 restoring everything from the earlier versions
- [design/plan-history/](design/plan-history/) — the original plan files, unchanged (v1 from session c25864f3, v4 approved in session 001)
- [ARCHITECTURE.md](ARCHITECTURE.md) — shape, hexagonal layers, the type-architecture table (which mistake each type makes impossible), sync, Connect, scrobbles, perf budgets, auth
- [DEPLOY.md](DEPLOY.md) — homeserver survey (service model, gate toolbox, OIDC clients, fence) and the draft chorus deployment; nothing applied
- [design/DESIGN-UI.md](design/DESIGN-UI.md) — the design direction (draft): record-sleeve idea, inherited Atlas/fileparty rules, 14 innovations, type, wireframes, open questions
- [design/STORE.md](design/STORE.md) — the store (schema, single writer, `WriteTx` + change log, offline sqlx) and the scanner (identity from tags, stages, measurements on the real library)
- [design/SUBSONIC.md](design/SUBSONIC.md) — the OpenSubsonic adapter: methods that work, ids, XML/JSON, temporary auth, how to run it for Symfonium/Feishin, measurements
- [design/AUTH.md](design/AUTH.md) — devices, scopes, hashed API keys, derived app passwords (and why not hashed), signed URLs, revocation by generation, log hygiene, the `chorusd user/device` commands; OIDC login, linking policy, sessions, `Authed<S>`, the Dex end-to-end test; device logins (native pairing, the IdP device flow, `chorus login`) with the prior art surveyed; the client address behind trusted proxies (`--forwarded-for-from`) and the OIDC `return_to`
- [design/SCROBBLES.md](design/SCROBBLES.md) — scrobbles (M2): prior art surveyed, play events vs listens, the listen rule, dedup, linking (resolver v1), the outbox state machine, every ingress endpoint (ListenBrainz `/1/`, Last.fm `/2.0/`, Subsonic `scrobble`, `/api/plays`), how to point Pano/Web Scrobbler/multi-scrobbler/Symfonium at chorus, sink accounts (sealed credentials, `chorusd sink`, forwarding schedule, `chorusd import`), likes (love/hate) and listen deletes mirrored through typed outbox jobs, MusicBrainz matching (prior art, scoring, cache; off by default), link management (unlinked, suspicious, manual link/unlink, resolve), failure modes, open questions for the owner
- [design/API-SURFACE.md](design/API-SURFACE.md) — the plan for A6: every capability reachable over `/api`, the scope of each route (`curate` for library-wide changes, per-user data always the principal's own), the review inbox, journal and undo, manual edits, and how tests enforce it
- [design/API-FINISH.md](design/API-FINISH.md) — the A6 close-out audit: how "nothing left to expose" was checked, the gaps found, and the split (accounts, library, wire, mirror)
- [design/MIRROR.md](design/MIRROR.md) — the client mirror redesigned: DTO documents + rows, the reference index, bulk snapshot routes, the plan per `Change`, one `Reads` trait for online/offline, the generalised write outbox, the parity test
- [design/MANUAL-EDITS.md](design/MANUAL-EDITS.md) — manual library edits: per-field locks (`user_override`), renames as `user` aliases, one undoable journal event per field; slice 1 built (renames, release/album/recording/artist fields, hide lock, copy provenance)
- [design/SETTINGS.md](design/SETTINGS.md) — settings in the DB: per-user settings (`/api/me/settings`, mirrored; `show_hidden` honoured by catalogue reads) built; server settings and several library directories designed
- [REFACTOR-library-dirs.md](REFACTOR-library-dirs.md) — several library directories (settings slice 3): plan, defaults taken, steps; not built
- [design/API.md](design/API.md) — the native API: library routes, signed stream/cover URLs, the shared playback module, performance (cold first request fixed)
- [design/SYNC.md](design/SYNC.md) — sync: change notifications, `GET /api/sync` cursors and resets, the `/api/events` WebSocket push (privacy, coalescing, 4401 on revocation), measurements
- [design/CONNECT.md](design/CONNECT.md) — Chorus Connect: the versioned per-user queue (REST, 409 on stale), the live hub (presence, takeover, transfer, remote control) on the events socket, the owner's Spotify-style choices
- [design/COPY-RULES.md](design/COPY-RULES.md) — which copy plays, per user: song pins and rules by format, source or stream, at edition/album/artist/everything, per network
- [design/OPENAPI.md](design/OPENAPI.md) — the OpenAPI 3.1 document (utoipa, routes and docs registered together), the committed snapshot `api/openapi.json`, the generated TypeScript client with branded ids, three wire bugs it found, why no Kotlin client (yet)
- [api/openapi.json](api/openapi.json) — the API contract snapshot (generated; `CHORUS_BLESS=1 cargo test -p chorus-api --test openapi`)
- [design/PERF.md](design/PERF.md) — the perf harness (`crates/chorus-perf`, `scripts/perf.sh`): synthetic 100k library, budgets vs the real binary, measurements and diagnoses over time
- [design/SINKS-IMPORTS.md](design/SINKS-IMPORTS.md) — outgoing scrobble sinks (ListenBrainz, Last.fm: batching, signatures, rate limits, error classes) and the streaming history importers (ListenBrainz, Last.fm, Maloja, Spotify) in `chorus-providers`; prior art, failure modes, open questions
- [design/SEARCH.md](design/SEARCH.md) — search: the in-memory index (`chorus-search`), the ranking criteria and model, freshness; why not FTS5
- [design/CLIENT-CORE.md](design/CLIENT-CORE.md) — client-core (M3): modules, the hand-written API client and its error admission table, the shared `chorus-wire` DTO crate (what moved, what stayed and why), the SQLite mirror, the sync engine (exhaustive change planner, one transaction per page), the player actor (single owner of queue and playback; play-event rules; LoadIds), the AudioBackend trait and the cpal design, the play-event outbox, offline and Connect designs, open questions
- [design/TUI.md](design/TUI.md) — the chorus TUI (M3): screens, tuna's keys as defaults, one action table for keymap/help/palette, the event loop, open questions
- [design/IDENTITY.md](design/IDENTITY.md) — proposal: one recording with many copies (format selector), album editions grouped, artist aliases and the artist-relation graph, safe merges
- [research/08-real-library-identity.md](research/08-real-library-identity.md) — the identity problem measured on the real library (read-only scan): ISRC on 71 %, MBID on 9 %, format pairs, missed merges, editions, multi-artist strings
- [research/09-identity-prior-art.md](research/09-identity-prior-art.md) — prior art for the base schema: MusicBrainz/Discogs/AcoustID/ISRC (measured), beets/Picard/Lidarr/Navidrome/Roon, playlist formats, the owner's coldstore code, crates
- [research/10-organiser-models.md](research/10-organiser-models.md): local models for the organiser on the N100: a tiny filename tagger (ONNX in chorusd) first, Qwen3.5-2B in llama-server as fallback, logistic-regression scorer, e5-small embeddings; measured and estimated speeds, licences.
- [research/11-playlist-libraries.md](research/11-playlist-libraries.md): what A5 reuses for playlist files and ordering: `xspf` and `fractional_index` taken; `m3u` avoided (drops comment lines, ancient deps), so the M3U8 reader/writer and JSPF structs are ours.
- [research/12-playlist-players.md](research/12-playlist-players.md): what Spotify, Jellyfin, VLC, foobar2000, Strawberry, Rhythmbox, Android players do with M3U8/XSPF; the fixes chorus took and a hand test plan.
- [REFACTOR-base-schema.md](REFACTOR-base-schema.md) — the base schema redesign (identity, copies with segments, journal/redirects, playlists, credits/works, raw tag history): design for review
- [REFACTOR-public-ids.md](REFACTOR-public-ids.md) — A6 step 1: uuids on the wire (API and Subsonic), 308 for merged ids, `retired_uid` so deletes still name their uuid
- [CREDITS.md](CREDITS.md) — code copied with notices, planned sources by milestone, specs reimplemented
- [HISTORY.md](HISTORY.md) — generated from the git log by `scripts/update-history.sh`

## Decisions (ADRs)
- [adr/0001-modular-monolith-sqlite.md](adr/0001-modular-monolith-sqlite.md) — one binary, one SQLite file, sqlx
- [adr/0002-binary-names.md](adr/0002-binary-names.md) — `chorusd` (server) and `chorus` (TUI/CLI)
- [adr/0003-domain-types.md](adr/0003-domain-types.md) — invariants live in chorus-domain types
- [adr/0004-tier-is-derived.md](adr/0004-tier-is-derived.md) — recordings vs assets; the tier is computed
- [adr/0005-scrobble-hub.md](adr/0005-scrobble-hub.md) — chorus as the scrobble hub, events vs listens
- [adr/0006-auth-oidc-gate.md](adr/0006-auth-oidc-gate.md) — OIDC, chorus tokens, signed URLs, gate modes (amended: deployment modes)
- [adr/0007-client-core.md](adr/0007-client-core.md) — one Rust client-core; Android via UniFFI + Compose + Media3
- [adr/0008-single-writer-pool-and-offline-sqlx.md](adr/0008-single-writer-pool-and-offline-sqlx.md) — a one-connection write pool is the single writer; `sqlx::query!` with committed `.sqlx/` offline data

## Research (2026-12-08)
- [research/00-existing-systems.md](research/00-existing-systems.md) — coldstore's music subsystem, tuna, Jellyfin, Atlas: what chorus absorbs
- [research/01-clients-and-frameworks.md](research/01-clients-and-frameworks.md) — client forks, Android frameworks, Ladybird/Servo/CEF, Rust GUIs
- [research/02-servers-scrobblers-recommenders.md](research/02-servers-scrobblers-recommenders.md) — licence matrix, servers, scrobble stores, recommenders, release radar
- [research/03-metadata-acquisition-cd.md](research/03-metadata-acquisition-cd.md) — Spotify/MB/LB/Last.fm/Deezer status, acquisition, taggers, lyrics, CD, desktop crates
- [research/04-scrobble-projects-alistral-maloja-listendeck-koito.md](research/04-scrobble-projects-alistral-maloja-listendeck-koito.md) — the four projects the owner pointed at
- [research/06-design.md](research/06-design.md) — Material 3 Expressive, Apple HIG/Music, Plexamp/Symfonium/Spotify lessons, artwork colour + contrast, Wrapped, terminal players
- [research/05-oidc-authelia-gate.md](research/05-oidc-authelia-gate.md) — Authelia OIDC, native clients behind a gate, signed stream URLs
- [research/07-m3-clients.md](research/07-m3-clients.md) — M3 prior art (2026-12-09): tuna's UX and lessons, the owner's other projects, terminal clients (termusic, ncspot, rmpc, spotify-player, jellyfin-tui…), queue/offline models, audio crates (symphonia has no Opus; libopus adapter, cpal, rtrb, rubato, souvlaki), ratatui ecosystem, generated vs hand-written API client

## Memory and sessions
- [memory/MEMORY.md](memory/MEMORY.md) — memory index: quick facts, the owner's decisions
- [memory/sessions/session-002-2026-12-08.md](memory/sessions/session-002-2026-12-08.md) — session 002: sync, Chorus Connect, OpenAPI + the TypeScript client
- [memory/sessions/](memory/sessions/) — session logs

## Web (`web/`)
- Svelte 5 + Vite skeleton with TypeScript stricter than Atlas (`tsconfig.json` comments each flag) and eslint `strict-type-checked` with `as`/`!`/`any` banned; a negative test proved the rules fire (session 001)

## Scripts
- `scripts/gate.sh` — the quality gate (fmt, clippy pedantic `-D warnings`, tests, sqlx offline data check; web/Android stages switch on when present)
- `scripts/oidc-e2e.sh` — a real OIDC login (Dex in podman) against a real chorusd, scripted with curl; run after touching OIDC code
- `scripts/oidc-device-e2e.sh` — the real `chorus login` TUI through Dex's device flow and through native pairing; run after touching device-login code
- `scripts/sqlx-prepare.sh` — regenerate `.sqlx/` after changing a query or migration (`--check` verifies)
- `scripts/update-history.sh` — regenerate HISTORY.md after every commit
- `scripts/perf.sh` — release build + the performance budgets at 100k tracks (see design/PERF.md)
- `scripts/save_transcript.py`, `render_session.sh`, `remind_session_log.py`, `usage_guard.py`, `usagelib.py`, `log_notification.py` — session tooling mirrored from `~/.claude/hooks/`

_Updated in [session-001](memory/sessions/session-001-2026-12-08.md) and [session-002](memory/sessions/session-002-2026-12-08.md) — 2026-12-08._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (ADR 0006 amended)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (device logins)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (SCROBBLES.md)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (SINKS-IMPORTS.md)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (SCROBBLES.md: sink accounts)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (SCROBBLES.md: likes and deletes)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (SCROBBLES.md: matching and link management)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M3 design docs)._
_Updated in [session-005](memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (chorus-wire)._
_Updated in [session-006](memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (API-SURFACE.md)._
_Updated in [session-006](memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (research/11)._
_Updated in [session-006](memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (REFACTOR-public-ids)._
_Updated in [session-007](memory/sessions/session-007-2026-12-09.md) — 2026-12-09 (API-FINISH.md)._
_Updated in [session-008](memory/sessions/session-008-2026-12-10.md) — 2026-12-10 (SETTINGS.md, REFACTOR-library-dirs)._
