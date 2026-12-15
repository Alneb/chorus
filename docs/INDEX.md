# chorus docs index

**Start here:** [PLAN.md](PLAN.md) (what and in which order) → [ARCHITECTURE.md](ARCHITECTURE.md) (how and why) → [adr/](adr/).
- [GAPS.md](GAPS.md): the gap registry: every "not built / later / still open" item of the design docs with an id, status, milestone and phase, a generated status table, and the gate check (`scripts/gaps.py`) that fails on an untracked one.
- [AUDIT-owner-requests.md](AUDIT-owner-requests.md): every request, decision and question of the owner (sessions 001–012) checked against the docs, the code and the registry: done, tracked, answered but never written back, or forgotten (now registered); the owner's unanswered questions with defaults.
- [ROADMAP.md](ROADMAP.md): **the one order document** (v6, 2026-12-11): the history of every earlier roadmap and what it taught, the rules, where we are, stages 1–11 (debt → shuffle/queue → TUI daily driver → offline → vanilla → scrobbles → first deploy → discovery → web/phone → clean and complete → later), and every open gap placed in exactly one stage. The earlier roadmaps are in [design/plan-history/](design/plan-history/).

## Plan and architecture
- [PLAN.md](PLAN.md) — the merged plan (v1–v4): experiences E1–E9, scrobbles, server architecture, client-core, radio, auth, clients, design, integrations, milestones M0–M14, verification, open questions, plus §13 restoring everything from the earlier versions
- [design/plan-history/](design/plan-history/) — the original plan files, unchanged: [plan-v1](design/plan-history/plan-v1-2026-12-08.md) (the first plan) and [plan-v4](design/plan-history/plan-v4-2026-12-08.md) (approved in session 001)
- [ARCHITECTURE.md](ARCHITECTURE.md) — how it fits together as built: the diagram, the crate map (what each crate owns and depends on), six data flows (scan, stream, play → listen → forward, write → sync, curation, Connect), the hexagonal rule as planned and as built, the type-architecture table (which mistake each type makes impossible), perf budgets, auth
- [DEPLOY.md](DEPLOY.md) — running chorus: the container image, first steps, the desktop app and its Flatpak, a read-only library, authentication modes, scrobbling, transcoding
- [CONTRIBUTING.md](CONTRIBUTING.md) — the gate, generated files, conventions · [SECURITY.md](SECURITY.md) — reporting vulnerabilities
- [design/DESIGN-UI.md](design/DESIGN-UI.md) — the design direction (draft): record-sleeve idea, inherited Atlas/fileparty rules, 14 innovations, type, wireframes, open questions
- [design/WEB.md](design/WEB.md) — one UI for browser, desktop and phone: two transports, the player interface, build order, the parity report, the mockups
- [design/STYLE.md](design/STYLE.md) — the chosen look: rules, themes, type, layouts, player bar
- [design/STORE.md](design/STORE.md) — the store as built: the one-file rule for `0001_schema.sql`, conventions, row ids vs uuids, every table by group, the single writer, `WriteTx` and the change log, the journal and its two undos, hidden-not-deleted, library directories and copies, scrobble accounts and the outbox, marks and copy choice, settings, playlists, tables only; the scanner, identity from tags, measurements, known gaps and stale code comments, build history
- [design/SUBSONIC.md](design/SUBSONIC.md) — the OpenSubsonic adapter: methods that work, ids, XML/JSON, temporary auth, how to run it for Symfonium/Feishin, measurements
- [design/AUTH.md](design/AUTH.md) — devices, scopes, hashed API keys, derived app passwords (and why not hashed), signed URLs, revocation by generation, log hygiene, the `chorusd user/device` commands; OIDC login, linking policy, sessions, `Authed<S>`, the Dex end-to-end test; device logins (native pairing, the IdP device flow, `chorus login`) with the prior art surveyed; the client address behind trusted proxies (`--forwarded-for-from`) and the OIDC `return_to`
- [design/SCROBBLES.md](design/SCROBBLES.md) — scrobbles (M2): prior art surveyed, play events vs listens, the listen rule, dedup, linking (resolver v1), the outbox state machine, every ingress endpoint (ListenBrainz `/1/`, Last.fm `/2.0/`, Subsonic `scrobble`, `/api/plays`), how to point Pano/Web Scrobbler/multi-scrobbler/Symfonium at chorus, sink accounts (sealed credentials, `chorusd sink`, forwarding schedule, `chorusd import`), likes (love/hate) and listen deletes mirrored through typed outbox jobs, MusicBrainz matching (prior art, scoring, cache; off by default), link management (unlinked, suspicious, manual link/unlink, resolve), failure modes, open questions for the owner
- [design/API-SURFACE.md](design/API-SURFACE.md) — the plan for A6: every capability reachable over `/api`, the scope of each route (`curate` for library-wide changes, per-user data always the principal's own), the review inbox, journal and undo, manual edits, and how tests enforce it
- [design/API-CURATION.md](design/API-CURATION.md) — the curation routes as built: the review inbox (one by one and in batches), the journal and undo, manual merges, scans, stats, jobs, who curates
- [design/API-LIBRARY-MODEL.md](design/API-LIBRARY-MODEL.md) — library reads on the new model: release groups with their editions and the default edition's reason, media and printed tracks, recordings with appearances, roles and copies (the format selector), artist profiles, streaming one chosen copy
- [design/API-PER-USER.md](design/API-PER-USER.md) — per-user routes: album and artist stars, ratings, shuffle/radio exclusions, preferences, and the Subsonic playlist methods
- [design/API-ADMIN.md](design/API-ADMIN.md) — accounts, devices, sinks, imports and admin over `/api`: every `chorusd` command reachable as a route, the decisions and what is not built
- [design/API-FINISH.md](design/API-FINISH.md) — the A6 close-out audit: how "nothing left to expose" was checked, the gaps found, and the split (accounts, library, wire, mirror)
- [design/MIRROR.md](design/MIRROR.md) — the client mirror redesigned: DTO documents + rows, the reference index, bulk snapshot routes, the plan per `Change`, one `Reads` trait for online/offline, the generalised write outbox, the parity test
- [design/MANUAL-EDITS.md](design/MANUAL-EDITS.md) — manual library edits: per-field locks (`user_override`), renames as `user` aliases, one undoable journal event per field; slice 1 built (renames, release/album/recording/artist fields, hide lock, copy provenance)
- [design/SETTINGS.md](design/SETTINGS.md) — settings in the DB: per-user settings (`/api/me/settings`, mirrored; `show_hidden` honoured by catalogue reads) built; server settings and several library directories designed
- [design/SERVER-PAGE.md](design/SERVER-PAGE.md) — the admin's Server page: an overview with problems, then tabs (Library · People & apps · Sources · Settings · Activity); storage and caches, outside services' health, the server's recent warnings and errors
- [design/APP.md](design/APP.md) — the desktop and Android app: Tauri around the web UI, the core plays and keeps music offline, the connect screen, one signing key, the Linux Flatpak
- [design/ICON.md](design/ICON.md) — the icon (three voices rising into one note): the master SVGs, `docs/scripts/icons.sh` making every size (Tauri, Android adaptive, web favicon), how it was chosen
- [REFACTOR-phone-ui.md](REFACTOR-phone-ui.md) — the web UI on a phone and the owner's web notes of 2026-12-14: names as links, the source mark, one sort control, header order, history, Connect on the phone; prior art and choices
- [REFACTOR-identification.md](REFACTOR-identification.md): why songs stayed "being identified", when two recordings are one (`rules-v2`), and the Tidy up page.
- [REFACTOR-library-dirs.md](REFACTOR-library-dirs.md) — several library directories (settings slice 3): plan, defaults taken, as built; the playlist folder and how playlist files follow it
- [REFACTOR-downloads-live.md](REFACTOR-downloads-live.md) — downloads and loading streams pushed over the event socket instead of polled, a copy's origin ranked by who set it (scan, download, owner), a download's life; prior art (Lidarr, Navidrome, beets)
- [REFACTOR-connect.md](REFACTOR-connect.md) — why Connect was flaky and showed an old song, what replaced it (turns, answered handoffs, a song's standing, pages without the server), and the order of deployment
- [design/SCHEMA-AUDIT.md](design/SCHEMA-AUDIT.md) — is the schema final? every table, milestone and some hypothetical features (social, DJ sets, several servers) checked against the schema; the owner's ten answers; applied to `0001` in session 009
- [design/API.md](design/API.md) — the native API: library routes, signed stream/cover URLs, the shared playback module, performance (cold first request fixed)
- [design/GENRES.md](design/GENRES.md) — genres: every source's claims kept apart, the spelling key, the curated list, which genres a song has (recording, else album, else artist), and browsing by genre in every client
- [design/ARTIST-INFO.md](design/ARTIST-INFO.md) — artist and album information: texts, links and portraits, where they come from, their licences, and every client's way to read them
- [design/FINGERPRINTS.md](design/FINGERPRINTS.md) — audio checksums and fingerprints, files moved outside chorus, AcoustID on demand
- [design/COVER-ART.md](design/COVER-ART.md) — cover art on the server: embedded pictures first (the owner's rule), then the folder image; the art cache (keys, invalidation, budget), thumbnails, prior art, real-library numbers
- [design/SYNC.md](design/SYNC.md) — sync: change notifications, `GET /api/sync` cursors and resets, the `/api/events` WebSocket push (privacy, coalescing, 4401 on revocation), measurements
- [design/CONNECT.md](design/CONNECT.md) — Chorus Connect: the versioned per-user queue (REST, 409 on stale), the live hub on the events socket (turns, answered handoffs, devices that outlive a connection, remote control), what a client keeps, the owner's Spotify-style choices
- [DEBT.md](DEBT.md) — generated technical-debt report (`docs/scripts/debt.py`): allows, ignored tests, long functions and files, layer exemptions, test binaries; cohesion split candidates; the gate ratchets every number (none may rise) against `debt-baseline.json`
- [LAYERS.md](LAYERS.md) — generated (`docs/scripts/layers.py`): which API operations client-core calls, the TUI reaches (certain / upper bound) and the web calls, per operation
- [DUPLICATES.md](DUPLICATES.md) — generated (`docs/scripts/duplicates.py`, jscpd): copied blocks in production code with both places, test-code clones per file
- [COMPLEXITY.md](COMPLEXITY.md) — generated (`docs/scripts/complexity.py`): cyclomatic complexity per Rust function, the ones over 15 (ratcheted)
- [UNUSED.md](UNUSED.md) — generated (`docs/scripts/unused.py`): public Rust functions nothing names, and those only tests call (ratcheted)
- [GAPS-BURNDOWN.md](GAPS-BURNDOWN.md) — generated (`docs/scripts/gapburn.py`, git history of GAPS.md): open vs done per version (chart), the commit that closed each gap, open-gap ages
- [COUPLING.md](COUPLING.md) — generated (`docs/scripts/coupling.py`, git history): file pairs that change together (across crates first) and commits × lines hotspots
- [COHESION.md](COHESION.md) — generated (`docs/scripts/cohesion.py`): function groups per source file (shared calls, fields, types, SQL tables; LCOM4 components and Louvain communities against a shuffled null model); the split candidates and where to cut them
- [REFACTOR-build-setup.md](REFACTOR-build-setup.md) — the build setup of session 013: sccache, mold, 4 jobs, `prune-targets.sh` + the daily timer (cargo 1.100's per-unit layout), capped.sh's disk floor and 2 build slots, a target/ per worktree; before/after measurements and why the test-crate count is the real bottleneck
- [REFACTOR-discovery-b1.md](REFACTOR-discovery-b1.md) — discovery B1 as built: the `chorus-extract` sidecar and its sandboxed supervisor, YouTube Music + YouTube behind breakers, provider search through the server (API, client-core, TUI key 5), the self-updating extractor (verify, canary, swap, watch, rollback, hold), the `available_at` finding, open questions
- [REFACTOR-discovery-b2.md](REFACTOR-discovery-b2.md) — discovery B2 as built: SoundCloud (search via its API through yt-dlp, unplayable tracks dropped, HLS resolve) and Bandcamp (native search, album pages and resolve, yt-dlp fallback), measurements, failure modes
- [REFACTOR-discovery-unified.md](REFACTOR-discovery-unified.md) — discovery, metadata and statistics as one thing: what was measured (and how ListenBrainz answers chorus), the artist graph and taste keyed by MusicBrainz ids, suggestions with reasons, the Discover home, the build order, risks, open questions, progress
- [REFACTOR-backend-feedback.md](REFACTOR-backend-feedback.md) — the backend half of the owner's web feedback of 2026-12-14 (session 020): why covers and pages were fetched again (per-answer cover URLs, every background change dropping every kept answer, uncached found pictures), pictures for albums and artists the library lacks (Cover Art Archive, Wikidata, fanart.tv, the catalogue file's images), the extractor queue and breakers after the live server paused every provider, two Discover queries planned before and after, G-380–G-388
- [REFACTOR-one-catalogue.md](REFACTOR-one-catalogue.md) — one catalogue (owner, 2026-12-14): the audit of every surface where owned and streamed music still differ, the prior art (Spotify, Apple Music, Plexamp, Symfonium, MusicBrainz, beets), the target model (`SongIs` on every row that names a song; guesses kept), the gaps ranked, the plan and what was built
- [REFACTOR-discovery-speed.md](REFACTOR-discovery-speed.md) — discovery speed and search quality as built (session 014): native InnerTube search with the sidecar as fallback, the URL cache, pre-resolve, warm-up, the DNS cache, the stream matcher (`stream_match`), the benchmark and the private eval tools and how to run them
- [design/CAPABILITIES.md](design/CAPABILITIES.md) — the feature-propagation matrix [G-112]: one row per feature, one column per layer (API, Subsonic, client-core, TUI, web), parsed by a test so a missing layer is a failing check or a registered gap
- [design/SHUFFLE.md](design/SHUFFLE.md) — shuffle and the Spotify two-layer queue: three pickable algorithms (pure random, spread, weighted by taste) with their formulas, constants and measurements on the real library, the queue data model, QueueOps, Connect/Subsonic mapping, the owner's answers
- [design/COPY-RULES.md](design/COPY-RULES.md) — which copy plays, per user: song pins and rules by format, source or stream, at edition/album/artist/everything, per network
- [design/OPENAPI.md](design/OPENAPI.md) — the OpenAPI 3.1 document (utoipa, routes and docs registered together), the committed snapshot `api/openapi.json`, the generated TypeScript client with branded ids, three wire bugs it found, why no Kotlin client (yet)
- [api/openapi.json](api/openapi.json) — the API contract snapshot (generated; `CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::`)
- [design/PERF.md](design/PERF.md) — the perf harness (`crates/chorus-perf`, `scripts/perf.sh`): synthetic 100k library, budgets vs the real binary, measurements and diagnoses over time
- [design/SINKS-IMPORTS.md](design/SINKS-IMPORTS.md) — outgoing scrobble sinks (ListenBrainz, Last.fm: batching, signatures, rate limits, error classes) and the streaming history importers (ListenBrainz, Last.fm, Maloja, Spotify) in `chorus-providers`; prior art, failure modes, open questions
- [design/LISTEN-MERGE.md](design/LISTEN-MERGE.md) — merging ListenBrainz + Last.fm (CSV) + Spotify histories into one LB-format import zip (`docs/scripts/listen-merge.py`): every export format met, the dedup windows and why, the Spotify-only listen rule, Last.fm rename aliases
- [design/SEARCH.md](design/SEARCH.md) — search: the in-memory index (`chorus-search`), the ranking criteria and model, freshness; why not FTS5
- [design/DISCOVERY.md](design/DISCOVERY.md) — phase B designed (built after the debt step): the owner's three rounds of answers, the Python extractor sidecar and its update/canary/rollback, signed remote hits and materialising, the 25 GB stream cache and owning a song as a library file, the local Spotify catalogue (popularity ≥ 1), merged search and the search-quality target (top-1 ≥ 90 %), real discovery without charts (generators → personal ranker → diversity, every item with its why), ListenBrainz personalised playlists, holes, CSV, captures, B0–B12, G-160–G-189
- [design/CLIENT-CORE.md](design/CLIENT-CORE.md) — client-core (M3): modules, the hand-written API client and its error admission table, the shared `chorus-wire` DTO crate (what moved, what stayed and why), the SQLite mirror, the sync engine (exhaustive change planner, one transaction per page), the player actor (single owner of queue and playback; play-event rules; LoadIds), the AudioBackend trait and the cpal design, the play-event outbox, offline and Connect designs, open questions
- [design/TUI.md](design/TUI.md) — the chorus TUI (M3), first slice built (session 010): screens, tuna's keys as defaults, one action table for keymap/help/palette, the event loop, open questions
- [design/TAGS-AND-RENAMER.md](design/TAGS-AND-RENAMER.md) — the tag writer (manual only, Picard's mapping as a typed table, temp copy + verify + fsync + rename), the renamer and folder reorganiser (a typed template grammar, dry-run previews with typed refusals, sidecars, an intent log for crash safety, undo), the playlist write toggle; the default template measured on the owner's library (85.3 % of paths reproduced); open questions
- [design/LYRICS.md](design/LYRICS.md) — synced lyrics: the owner's library measured, prior art (tuna, coldstore, LRC, OpenSubsonic songLyrics, Navidrome, LRCLIB, lofty), the data model and parse rules, scan behaviour (sidecars, embedded tags), precedence, API, the LRCLIB provider, clients
- [design/IDENTITY.md](design/IDENTITY.md) — identity, mostly implemented: one recording with many copies (format selector), album editions grouped, artist aliases and the artist-relation graph, safe merges; each part marked built, tables only or design only, with REFACTOR-base-schema §13's corrections applied
- [design/METADATA.md](design/METADATA.md) — the metadata track's design (MD0): metadata as the brain every inflow passes through (scanner, scrobbles, imports, playlists, discovery, outside sources, manual edits); the inventory of today's normalisers, parsers, judges and source vocabularies on main, `catalogue` and `discovery`; the `chorus-metadata` crate, observations, per-field claims and consensus, one judge with a policy per purpose, the general lookup API, the two-way discovery contract, sources, schema, the explorer in the clients, what moves where (facade first, move last), MD1–MD8 in steps, prior art, questions for the owner
- research/08 (not published: measurements on a private library) — the identity problem measured on a real library: ISRC on 71 %, MBID on 9 %, format pairs, missed merges, editions, multi-artist strings
- [research/09-identity-prior-art.md](research/09-identity-prior-art.md) — prior art for the base schema: MusicBrainz/Discogs/AcoustID/ISRC (measured), beets/Picard/Lidarr/Navidrome/Roon, playlist formats, the owner's coldstore code, crates
- [research/10-organiser-models.md](research/10-organiser-models.md): local models for the organiser on the N100: a tiny filename tagger (ONNX in chorusd) first, Qwen3.5-2B in llama-server as fallback, logistic-regression scorer, e5-small embeddings; measured and estimated speeds, licences.
- [research/11-playlist-libraries.md](research/11-playlist-libraries.md): what A5 reuses for playlist files and ordering: `xspf` and `fractional_index` taken; `m3u` avoided (drops comment lines, ancient deps), so the M3U8 reader/writer and JSPF structs are ours.
- [research/16-perf-static-review.md](research/16-perf-static-review.md): cold static performance review (session 013): 18 findings ranked by impact at 100k tracks / 1M listens (quadratic change dedup, resolver re-run per scan, identify inside the write tx, per-file touch UPDATEs, Subsonic loading every mark per request, TUI full reload per change…), new perf.sh modes to measure them, build-loop items
- [research/18-feature-inventory.md](research/18-feature-inventory.md): missing features and API inventory (session 015): all 87 OpenSubsonic endpoints against the dispatcher (26 built, 58 missing with ids, 3 proposed won't), features comparable servers ship, new gaps G-242–G-255. (17 is the catalogue branch's tiers doc; 19 the discovery branch's stream-speed doc)
- [research/17-catalogue-tiers.md](research/17-catalogue-tiers.md): the Spotify catalogue preparation run on the home server for popularity ≥ 10 and ≥ 1 (session 013): rows, sizes (final, schema 2 with the extras merged: 5.20 / 18.80 GB), library ISRC coverage (97.2 % / 99.2 %), the extras (audio features, track info, artist–album edges, images), the library songs missed and the rescue of new releases, search strategies benched (artist-first: warm p95 0.7 / 2.4 ms), a recommendation
- [design/CATALOGUE.md](design/CATALOGUE.md) — the prepared Spotify catalogue file: tables, encodings and how to decode them, the merged extras, meta, the search paths with measured latency (artist-first beats FTS bm25 ~100×), caveats and notes for the future metadata-lookup API
- [research/14-shuffle.md](research/14-shuffle.md): shuffle prior art (Spotify 2014 + 2025, Fiedler's balanced shuffle, iTunes, MPD, mpv, tuna, foobar2000, the perception literature, weighted sampling without replacement, Rust crates): what chorus takes and avoids.
- [research/12-playlist-players.md](research/12-playlist-players.md): what Spotify, Jellyfin, VLC, foobar2000, Strawberry, Rhythmbox, Android players do with M3U8/XSPF; the fixes chorus took and a hand test plan.
- [research/15-tag-writing-renaming.md](research/15-tag-writing-renaming.md): prior art for writing tags and renaming: Picard's tag mapping and naming scripts, beets' path formats and `beet move --pretend`, Mp3tag, puddletag, f2/brename undo logs, lofty's write path and its defaults to override, atomic writes, journals; the owner's layout and sidecars measured
- [research/13-discovery.md](research/13-discovery.md): B0 survey: a broad survey of discovery methods (CF and ListenBrainz's ALS, the artist graph, release radar, human curation, audio content, serendipity) with what we take and avoid; tuna's LB playlist sync; YouTube Music/yt-dlp/Bandcamp/SoundCloud measured; the Rust `yt-dlp` crate vs our update + canary + rollback; **the Spotify Parquet mirror measured: remote lookups not viable** (6.5 GiB per ISRC lookup; tier sizes exact); the search-quality baseline.
- [research/19-stream-speed.md](research/19-stream-speed.md): how fast search and resolve are (p50/p95, cold/warm), Rust vs Python (PyO3, ytmapi-rs, the `yt-dlp` and `youtube_dl` crates, deno vs QuickJS measured), the decision (native InnerTube search, yt-dlp sidecar for resolve, URL cache, pre-resolve, warm-up), and the search-quality eval on the owner's history.
- [research/20-blending-recommendations.md](research/20-blending-recommendations.md): how ranked lists of several recommenders are fused, and what chorus takes.
- [research/22-connect-sessions.md](research/22-connect-sessions.md): how Spotify Connect, Cast, SyncPlay, Music Assistant, MPRIS and Android keep one playing session.
- [research/21-identification-and-matching.md](research/21-identification-and-matching.md): how beets, Picard, Lidarr and Navidrome decide that two things are the same, and what chorus takes.
- [REFACTOR-base-schema.md](REFACTOR-base-schema.md) — the base schema redesign (identity, copies with segments, journal/redirects, playlists, credits/works, raw tag history): the design, §13's corrections to IDENTITY.md, §14's steps with A2–A5 "as built" notes
- [REFACTOR-public-ids.md](REFACTOR-public-ids.md) — A6 step 1: uuids on the wire (API and Subsonic), 308 for merged ids, `retired_uid` so deletes still name their uuid
- [REFACTOR-scrobble-accounts.md](REFACTOR-scrobble-accounts.md) — several scrobble accounts per person, each a protocol at an address (listenbrainz.org, Koito, Libre.fm…), optional backfill: design, decisions while building, tests
- [REFACTOR-ui-interactions.md](REFACTOR-ui-interactions.md) — the web UI's interactions (session 023): the audit of every page's menus, gestures and keys, prior art (Spotify, Feishin, Supersonic, Navidrome, Jellyfin, Tauon, foobar2000; Svelte libraries), the one typed action model behind every "…", right click, long press, key and selection, what was built and what remains
- [REFACTOR-services.md](REFACTOR-services.md) — adapters go through services (session 012): one `Services` handle with an area per module, `ServiceError` and one mapping per adapter, the baseline and final store-use counts, duplicated logic merged, and the enforcing test (`tests/layers.rs` + chorus-store out of the adapters' dependencies)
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

## Working notes
The maintainers' working notes (session logs, the decision log, deployment notes for one
installation) are kept in a private repository checked out at `docs/memory/`. Documents here
sometimes cite them ("session 008", `decisions_owner.md`) as the source of a decision; the
decision itself is always restated in the public document.

## Web (`web/`)
- Svelte 5 + Vite skeleton with TypeScript stricter than Atlas (`tsconfig.json` comments each flag) and eslint `strict-type-checked` with `as`/`!`/`any` banned; a negative test proved the rules fire (session 001)

## Scripts
- `scripts/rustscan.py` — the light Rust scan the measurement scripts share: each fn, its owner, exact body and span; calls resolved by name, owner and receiver
- `scripts/layers.py` — API reach per client layer → LAYERS.md
- `scripts/duplicates.py` — runs jscpd (pinned in `scripts/jscpd/`), sorts clones into production and test code → DUPLICATES.md and debt.py's `duplicate_blocks`
- `scripts/complexity.py` — cyclomatic complexity per function → COMPLEXITY.md
- `scripts/unused.py` — public functions nothing calls / only tests call → UNUSED.md
- `scripts/gapburn.py` — the gap registry over time → GAPS-BURNDOWN.md
- `scripts/coupling.py` — change coupling and hotspots from git history → COUPLING.md
- `scripts/cohesion.py` — function groups per file, split candidates → COHESION.md and debt.py's `split_candidates`
- `scripts/ci-annotate.mjs` — runs a CI step and turns a failure into GitHub annotations (the failed gate stage, compile errors, failing tests)
- `scripts/identity-goals.py` — measures research/08's identity goals on scan databases side by side (read-only)
- `scripts/identity-report.py` — measures the identity problem in one scan database (read-only)
- `scripts/gate-snapshot.sh` — the gate on a snapshot of the working tree, so editing can go on while it runs
- `scripts/gate.sh` — the quality gate (fmt, clippy pedantic `-D warnings`, tests, sqlx offline data check; web/Android stages switch on when present). CI runs the same stages (`.github/workflows/ci.yml`); the container image: `Dockerfile`, `.github/workflows/image.yml`
- `scripts/oidc-e2e.sh` — a real OIDC login (Dex in podman) against a real chorusd, scripted with curl; run after touching OIDC code
- `scripts/oidc-device-e2e.sh` — the real `chorus login` TUI through Dex's device flow and through native pairing; run after touching device-login code
- `scripts/tui-demo.sh` — try the TUI in one command: builds `chorusd` and `chorus`, generates a small Opus library, starts a throwaway server, opens the TUI (`--smoke`: headless check). See design/TUI.md §As built
- `scripts/sqlx-prepare.sh` — regenerate `.sqlx/` after changing a query or migration (`--check` verifies)
- `scripts/update-history.sh` — regenerate HISTORY.md after every commit
- `scripts/perf.sh` — release build + the performance budgets at 100k tracks (see design/PERF.md)

_Updated in sessions 001–009 — 2026-12-08 to 2026-12-10 (session 009: public repository layout; REFACTOR-scrobble-accounts)._
_Updated in session-010 — 2026-12-10 (A7: the four API design docs and three scripts added; STORE, IDENTITY, ARCHITECTURE, SCHEMA-AUDIT and REFACTOR-base-schema entries updated to their state)._
_Updated in session-010 — 2026-12-10 (TUI first slice, tui-demo.sh)._
_Updated in session-012 — 2026-12-10 (GAPS.md)._
_Updated in session-012 — 2026-12-10 (REFACTOR-services added)._
_Updated in session-012 — 2026-12-10 (LYRICS.md added)._
_Updated in session-012 — 2026-12-10 (COVER-ART added)._
_Updated in session-012 — 2026-12-11 (owner-request audit added)._
_Updated in session-013 — 2026-12-11 (shuffle design linked; owner's answers in SHUFFLE.md)._
_Updated in session-013 — 2026-12-11 (TAGS-AND-RENAMER.md, research/15)._
_Updated in session-013 — 2026-12-11 (research/13 and DISCOVERY.md added)._
_Updated in session-013 — 2026-12-11 (DEBT.md, REFACTOR-build-setup.md)._
_Updated in session-013 — 2026-12-11 (research/16 perf review)._
_Updated in session-013 — 2026-12-11 (REFACTOR-discovery-b1.md)._
_Updated in session-014 — 2026-12-11 (research/19 stream speed)._
_Updated in session-015 — 2026-12-11 (measurement scripts)._
_Updated in session-016 — 2026-12-11 (design/METADATA.md)._
_Updated in session-013 — 2026-12-11 (research/17 catalogue tiers)._
_Updated in session-013 — 2026-12-11 (design/CATALOGUE.md)._
_Updated after session-017 — 2026-12-12 (GENRES added)._
_Updated after session-017 — 2026-12-12 (ARTIST-INFO added)._
_Updated after session-017 — 2026-12-12 (FINGERPRINTS added)._
_Updated after session-017 — 2026-12-13 (SERVER-PAGE.md)._
_Updated in session-022 — 2026-12-14 (REFACTOR-one-catalogue.md)._
_Updated in session-023 — 2026-12-14 (REFACTOR-ui-interactions.md)._
_Updated in [session-025](memory/sessions/session-025-2026-12-14.md) — 2026-12-14 (the desktop Flatpak in DEPLOY and APP)._
_Updated in session-020 — 2026-12-14 (REFACTOR-backend-feedback.md)._

_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (REFACTOR-phone-ui)._
_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15._
_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15 (REFACTOR-identification)._
