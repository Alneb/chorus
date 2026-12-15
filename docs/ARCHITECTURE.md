# chorus architecture

_The living description of how chorus is built. The plan ([PLAN.md](PLAN.md)) says what we build, [ROADMAP.md](ROADMAP.md) in which order.
This file says how it fits together and why. Decisions are recorded one per file in [adr/](adr/)._

**State (session 010, 2026-12-10):** the server core (M1), scrobbles (M2) and the base schema with its API (phase A, A1–A6) are built. client-core (M3) is built except the Connect client, the offline manager and the cpal backend; the terminal client only logs in and is rebuilt in phase C; the web UI has its login and pairing screens. The store in detail: [design/STORE.md](design/STORE.md).

## Shape

```
  third-party players        third-party scrobblers        chorus's own clients (screens only)
  Symfonium, Feishin, …      Pano, Web Scrobbler,          chorus TUI (to be rebuilt)   web UI (Svelte, TS)
         │                   multi-scrobbler                      │                        │
         │                          │                     chorus-client-core              │ generated
         │                          │                     (API client, SQLite mirror,     │ TS client
         │                          │                      sync engine, player, outbox)    │
         │ OpenSubsonic /rest       │ /1/  /2.0/                  │ /api + /api/events (WebSocket)
         ▼                          ▼                             ▼                        ▼
 ┌─────────────────┐       ┌──────────────┐       ┌────────────────────────────────────────────┐
 │ chorus-subsonic │       │  chorus-lb   │       │ chorus-api (axum, OpenAPI)                  │  adapters
 └───┬─────────┬───┘       └──────┬───────┘       └──────┬──────────────────────────────┬──────┘
     │ reads,  │ playback,        │                      │ scans, playback, scrobbles,  │ reads, per-user
     │ own     │ scrobbles        │                      │ Connect, search, playlists   │ writes, curation
     │ writes  ▼                  ▼                      ▼                              │
     │   ┌──────────────────────────────────────────────────────────────────┐          │
     │   │ chorus-services: scanner · scans · playback + transcode cache ·    │          │  use cases
     │   │ scrobbles (rule, resolver, outbox pass) · Connect · search index · │          │
     │   │ playlist files (M3U8/XSPF/JSPF mirror)                            │          │
     │   └───────────────┬───────────────────────────────────┬──────────────┘          │
     │                   │                                   │ chorus-search           │
     ▼                   ▼                                   │ (in-memory ranking)     ▼
 ┌──────────────────────────────────────────────────────────────────────────────────────────┐
 │ chorus-store: SQLite (WAL, one writer), WriteTx + change log, journal + undo, uuids and   │  store
 │ redirects, read models                                                                    │
 └──────────────────────────────────────────────────────────────────────────────────────────┘
   chorus-auth: server key, devices, API keys, sessions, passwords, OIDC, sealed credentials
   chorus-providers: ListenBrainz, Last.fm, MusicBrainz, LRCLIB clients; history importers;
                     the chorus-extract sidecar supervisor + updater; stream providers (YTM, YouTube)
   chorus-wire: the /api DTOs, shared by chorus-api and chorus-client-core
   chorus-domain: pure types and rules (no IO), used by every crate
   chorus-server (`chorusd`): wires all of the above, runs the background tasks, the admin CLI
```

- **Modular monolith.** One binary (`chorusd`), one SQLite file ([ADR 0001](adr/0001-modular-monolith-sqlite.md)). The **files on disk are the library's truth**: the database is an index plus user data, and a rescan rebuilds the index. User data (listens, likes, ratings, playlists, the journal) is not rebuildable and is backed up; listens import and export in ListenBrainz's format.
- **Binaries** ([ADR 0002](adr/0002-binary-names.md)): `chorusd` (crate `chorus-server`) is the server; `chorus` (crate `chorus-tui`) is the terminal client and CLI. `chorus-perf` is a benchmark runner against the release `chorusd`.
- **One wire vocabulary.** `chorus-wire` holds the native API's bodies and event-socket messages (DTOs). chorus-api serves them and derives its OpenAPI document from them (committed as `docs/api/openapi.json`, from which the web's TypeScript client is generated); chorus-client-core decodes the same types, so a renamed field breaks the client's build, not a user. It depends only on serde and chorus-domain (utoipa behind a feature), so it builds for Android. See [design/CLIENT-CORE.md §Wire types](design/CLIENT-CORE.md) and [design/OPENAPI.md](design/OPENAPI.md).
- **Public ids are uuids.** Row ids never leave the server: every entity a client can name has a UUIDv7, a merged-away uuid answers 308 with the survivor, and a deleted one still names itself in the change log ([REFACTOR-public-ids.md](REFACTOR-public-ids.md)).

### Hexagonal, as planned and as built
- **The plan:** adapters never touch the store; they call services. A feature built once (a radio, a lyric source, a like) therefore appears in every client, third-party ones included. `chorus-services`' crate doc still states this rule.
- **As built (session 012, [REFACTOR-services.md](REFACTOR-services.md)):** the rule holds for chorus-api and chorus-subsonic. Both build one `chorus_services::Services` handle per request (`ApiState::svc()`, `SubsonicState::svc()`) and reach every read and write through its areas (`library`, `catalog`, `ids`, `accounts`, `settings`, `curation`, `edits`, `playlists`, `per_user`, `copies`, `sinks`, `sync`, `queue`, plus the older `Scrobbles`, `Search`, `Scans`, `connect::Hub`, `playback`). Multi-step writes are one service method each, with the transaction inside the service; row types come from `chorus_services::model`; service errors map to HTTP or Subsonic errors in one place per adapter.
  - **Enforced twice:** chorus-store is not in either adapter's `[dependencies]` (only a dev-dependency, for test fixtures), so naming it does not compile; and `crates/chorus-api/tests/layers.rs` (shared with chorus-subsonic) fails, naming `file:line`, on any `chorus_store`, any store use outside the one accessor, or a write transaction in adapter source.
  - `chorus-lb` goes through `chorus-services::scrobble` for everything with behaviour; it still names chorus-store for a few row types and its auth checks (not yet covered by the test).
- **Why it matters:** the rules sit below the adapters (chorus-domain's types, the store's `WriteTx` methods that record their own sync changes and journal entries), and now the composition of several store calls into one use case does too: where both adapters had their own copy (Subsonic's and `/api`'s playlist entry building, for one), one service method replaces both.

## Crate map
| Crate | Layer | Owns | Depends on (chorus crates) |
|---|---|---|---|
| `chorus-domain` | core | ids (`Id<T>`, `Uid<T>`, `Mbid<T>`), names and keys, credits and the splitter, titles and identity rules, assets and provenance, listens and the listen rule, likes, ratings, playlists, the outbox state machine, `Change`, scopes, settings, copy rules, `wire_enum!`. No IO, no async | — |
| `chorus-metadata` | core | the metadata brain's rules: observations, claims, field policies and consensus, purposes, length profiles, the alias book, the lookup ports; re-exports the domain's rule files until they move here ([design/METADATA.md](design/METADATA.md)). Pure; its adapters are `chorus-metadata-sources` | domain |
| `chorus-metadata-sources` | adapters | the brain's sources, one Cargo feature each: MusicBrainz (the gated client, moved from chorus-providers; release/recording/artist records) and the Spotify catalogue file (read-only SQLite). Wired by chorus-server alone (the layer test) | domain, metadata, providers (the shared HTTP stack) |
| `chorus-store` | store | the SQLite schema (`migrations/0001_schema.sql`), the single writer, `WriteTx` and the change log, merges and the journal, every query ([design/STORE.md](design/STORE.md)) | domain, metadata, search |
| `chorus-search` | core | the in-memory search index and its ranking model ([design/SEARCH.md](design/SEARCH.md)). Pure | — |
| `chorus-auth` | services | the server key, API keys, derived Subsonic app passwords, signed URLs, argon2id passwords, OIDC, device pairing and the IdP device flow, sealed service credentials ([design/AUTH.md](design/AUTH.md)) | domain, store |
| `chorus-services` | services | the scanner and background scans (lyrics sidecars and tags included), lyrics reads and the provider sweep ([design/LYRICS.md](design/LYRICS.md)), playback and the transcode cache, scrobbles (the rule, the resolver, the outbox pass, likes and links), Chorus Connect, the search index's life cycle, the playlist file mirror and imports; discovery's provider search with its answer cache (`discover`, [design/DISCOVERY.md](design/DISCOVERY.md)) | domain, wire, store, search, providers |
| `chorus-providers` | adapters (outgoing) | HTTP clients for ListenBrainz, Last.fm, MusicBrainz and LRCLIB behind capability traits, the streaming history importers ([design/SINKS-IMPORTS.md](design/SINKS-IMPORTS.md)), and discovery's stream side: the `chorus-extract` sidecar's supervisor (`extract`), its updater (`extract::update`) and the `StreamProvider` adapters with their breaker and rate bucket (`stream`; [design/DISCOVERY.md](design/DISCOVERY.md)) | domain |
| `chorus-wire` | adapters (shared) | every `/api` body and event-socket message | domain |
| `chorus-api` | adapters (incoming) | the native API: about 110 routes under `/api`, the `/api/events` WebSocket, signed `/stream` and cover URLs, login routes per deployment mode, `Authed<S>` scope extractors, the OpenAPI document ([design/API.md](design/API.md), [design/API-SURFACE.md](design/API-SURFACE.md)) | domain, wire, auth, services (store: tests only) |
| `chorus-subsonic` | adapters (incoming) | OpenSubsonic under `/rest` for third-party players ([design/SUBSONIC.md](design/SUBSONIC.md)) | domain, auth, services (store: tests only) |
| `chorus-lb` | adapters (incoming) | the ListenBrainz `/1/` and Last.fm `/2.0/` ingress for scrobblers ([design/SCROBBLES.md](design/SCROBBLES.md)) | domain, store, auth, services |
| `chorus-server` | binary | `chorusd`: start-up, the router, the background tasks (outbox, now playing, playlist mirror, housekeeping, the MusicBrainz sweep, the LRCLIB lyrics sweep), forwarding accounts (`sinks::AccountSink`), and the admin CLI (`serve`, `scan`, `stats`, `settings`, `jobs`, `dir`, `user`, `device`, `sink`, `listens`, `playlist`, `import`; `cli_parity.rs` checks both ways that every command maps to API operations or says why not, and every admin route has a command) | all of the above |
| `chorus-client-core` | client | everything a client does that isn't drawing: the typed API client, login and stored credentials, the SQLite mirror and the sync engine, the `Reads` trait over server and mirror, the safe-write outbox, the player actor and the audio backend trait, the play-event outbox ([design/CLIENT-CORE.md](design/CLIENT-CORE.md), [design/MIRROR.md](design/MIRROR.md)) | domain, wire |
| `chorus-tui` | client | `chorus`: today only `chorus login <server>`; the screens are rebuilt from scratch in phase C ([design/TUI.md](design/TUI.md)) | client-core, domain |
| `chorus-perf` | tooling | the performance budgets against the real release binary on a synthetic 100k-track library ([design/PERF.md](design/PERF.md)) | domain, store, auth |
| `chorus-jobs` | — | a placeholder: its crate doc describes a durable typed job queue, but it holds no code yet and nothing depends on it. Background work today is tokio tasks in `chorusd` and the store's outbox tables | — |

Outside `crates/`: `web/` (Svelte 5 + Vite, strict TypeScript; login and pairing screens, types generated from the OpenAPI snapshot); `docs/scripts/` (the gate, sqlx offline data, perf, end-to-end OIDC tests, history).

## How data flows
1. **A scan** (`chorusd serve --scan`, `POST /api/admin/scans`, or `chorusd scan`): `chorus-services::scanner` walks one library directory, compares size + mtime, reads changed files with lofty (raw tags kept in `file_tags`, embedded lyrics into `lyrics`), reads new or changed `.lrc` sidecars, writes them through `WriteTx` in batches of 256 (identity from tags: MBID, ISRC, tag keys), runs the identify stage (merges and review items, each merge a journal event), then marks unseen files missing and settles (hides, never deletes). Every batch commits its `Change` rows; the search index is rebuilt; listens are relinked.
2. **A stream:** a client gets a signed URL from the API (or a Subsonic app calls `stream`). Both end in `chorus-services::playback`: the store's `served_copy` picks the copy (the user's pin, then their copy rules for the network, then `pick_rank`), the transcoder decides original or transcode from the client's wishes, and the answer is the file with HTTP Range or a cached ffmpeg transcode.
3. **A play becomes a listen and is forwarded:** client-core stores raw play events first and sends them to `/api/plays`; Subsonic apps send `scrobble`; scrobblers send ListenBrainz or Last.fm submissions. Each ends in `chorus-services::scrobble::Scrobbles`: the rule in chorus-domain (`judge`, `counts_as_listen`) decides, the store de-duplicates inside the write transaction and queues one `outbox` row per enabled scrobble account. `chorusd serve`'s outbox task claims due rows per protocol, `AccountSink` builds one `chorus-providers` client per account (credential unsealed with the server key), and an acknowledgement lands in `sink_ack` in the same transaction that marks the delivery sent. The resolver links listens' text to recordings.
4. **A write reaches every client:** a `WriteTx` method changes rows and records its `Change`; `commit` appends the change rows in the same transaction and bumps a `watch` channel; `/api/events` pushes the new sequence number to connected clients (only changes they may see); client-core's sync engine asks `GET /api/sync?since=<seq>`, plans each `Change` exhaustively, refetches the documents it affects, and writes them and the new cursor into the mirror in one transaction. A cursor the server can't continue from (compacted, or from another database) makes the client take a fresh snapshot through the bulk routes.
5. **Curation:** a curator decides a review item or merges by hand (`/api/reviews`, `/api/merges`), edits a field (`PATCH /api/library/…`, leaving a `user_override` lock), or writes a credit rule. Each is one journal event with an exact undo (`/api/history/{id}/undo`). A merge writes a redirect, so the old uuid answers 308, and sends `Delete` + `Upsert` changes.
6. **Connect:** each client is a device; the active one reports its player state over the events socket, others send commands, and the per-user queue in the store changes only by compare-and-swap on its version ([design/CONNECT.md](design/CONNECT.md)).

## Type architecture: invalid states are unrepresentable

Every row names a mistake that **does not compile** (or cannot be stored) in chorus, and the module that makes it so.

| Mistake made impossible | How | Where |
|---|---|---|
| Release id used as a recording id | `Id<T>` with a phantom entity type | `chorus-domain/src/id.rs` |
| A row id leaking onto the wire, or a uuid used as a row id | `Uid<T>` is a different type from `Id<T>`; wire types name entities only by `Uid` aliases | `id.rs`, chorus-wire |
| Artist MBID used as a recording MBID | `Mbid<T>`; nil UUID refused | `id.rs` |
| Malformed ISRC/UPC; UPC vs EAN spelling mismatch | validated `Isrc`, `Upc` (stored as EAN-13) | `id.rs` |
| "External id" strings of unknown origin | `ProviderRef` enum, one variant per service and kind | `provider.rs` |
| A Deezer/Discogs id treated as a stream | `PlayableRef` is the only content of `Asset::Remote` | `asset.rs` |
| Stored display credit drifting from the credited artists | `ArtistCredit` derives its display; never stored | `credit.rs` |
| Two "primary" names, or losing an old spelling | `Aliases` keeps exactly one primary; demoted names are kept; a partial unique index in the schema | `credit.rs`, `0001_schema.sql` |
| "Earth, Wind & Fire" split into three artists | weak separators never split alone; credit rules must spell the printed text exactly | `split.rs` |
| A FAT-illegal filename reaching the phone | `SafeName` (only constructor sanitises; property-tested) | `name.rs` |
| Writing outside the library | `LibRoot::join(&LibPath)` is the only absolute path | `path.rs` |
| Re-encoding a lossy file | the encoder takes `LosslessFile`, obtainable only for lossless codecs | `audio.rs` |
| A stored "lossless" flag or rank disagreeing with the files | `copy.lossless` and `copy.pick_rank` are generated columns (no tier is stored: ADR 0004) | `0001_schema.sql` |
| A copy's origin left behind by a move | `Origin::infer` from the path, settled every scan (`settle_origins`) unless the owner set it | `asset.rs`, `origin.rs` |
| Placing an unreviewed track | typestate `Arrival → Identified → Approved → Placed` | `pipeline.rs` |
| A recommendation or match without an explanation | `Match<T>`/`Pick<T>` require a non-blank `Why` | `why.rs` |
| A seek counted as listening | `HeardMs` is produced only by `PlayAccumulator`; the rule takes `HeardMs` | `time.rs`, `listen.rs` |
| A client over-reporting position | heard time capped by wall time + 2 s | `listen.rs` |
| A resent play event counted twice; events judged out of order | `judge` sorts by `EventSeq` and drops repeated seqs; the store keys events by (play, seq) | `listen.rs`, chorus-store `scrobble.rs` |
| A listen without an origin, or an import forwarded to Last.fm | `ListenOrigin` (Played{device}/External{client}/Imported{source}); `forwarded()` is false for imports; schema CHECKs tie origin to its columns | `listen.rs`, the scrobbles section of `0001_schema.sql` |
| A weak automatic link overwriting a better or manual one | `LinkMethod::may_replace` (manual always wins; others only by higher confidence); `Link` needs a `Match` with a `Why` | `link.rs` |
| A delivered scrobble sent again | `Delivery` state machine: `Sent` is terminal (`after`/`release` keep it); `settle` never updates a sent row; `sink_ack` (per account) excludes it from claims | `outbox.rs`, chorus-store `scrobble.rs` |
| A sealed credential moved to another account | the seal's AAD is (user, protocol, base URL) | chorus-auth `seal.rs` |
| A transient error cached as "no match" | `RetryClass` on every provider error; only `Permanent` is cacheable | `retry.rs` |
| A token in a log | `Secret<T>`: no Display/Serialize, Debug prints `***`, zeroised | `secret.rs` |
| A route without an authorisation requirement | `Authed<S: RequiredScope>` extractors over typed scopes; router-wide tests | `scope.rs`, chorus-api |
| An entity whose changes never sync | exhaustive `Change` with per-variant visibility | `change.rs` |
| An enum spelled one way in SQL, another in JSON; a schema CHECK behind the enum | `wire_enum!`: one list of names; store tests insert every `ALL` value | `wire.rs`, chorus-store tests |
| A write that changes synced data without a change-log row | repository writes are `WriteTx` methods that `record` their `Change`; `commit` appends them in the same transaction | chorus-store `write.rs` |
| A merge that loses rows to a cascade | merges move every referencing row from per-kind reference lists; a test compares the lists with the schema's foreign keys | chorus-store `merge.rs` |
| SQL that doesn't match the schema | `sqlx::query!` checked at compile time (offline data in `.sqlx/`, checked by the gate) | chorus-store |

## Sync (one state everywhere)
Every write appends a `Change` row in the same transaction. Clients call `GET /api/sync?since=<seq>`, and the WebSocket pushes new sequence numbers live. An offline client catches up incrementally; if its cursor is older than the compaction horizon (compaction is designed, not built) or belongs to another database, it takes a full snapshot. Shared data (the library) and private data (likes, stars, ratings, exclusions, listens, playlists, the queue, settings, copy pins and rules) use the same mechanism, filtered by `Change::visibility`. The client mirror stores the API's own documents (DTOs) with a reference index, so a change refetches exactly the documents that show it. Details: [design/SYNC.md](design/SYNC.md), [design/MIRROR.md](design/MIRROR.md).

## Devices and Chorus Connect
Each client is a registered device with capabilities and scopes. The active device reports its player state, and others subscribe and send commands (play, pause, seek, transfer). The queue lives on the server with a version number, so a handoff between devices is a compare-and-swap on that version. Nothing jumps devices by surprise (the owner's choice). See [design/CONNECT.md](design/CONNECT.md).

## Scrobbles
Raw `PlayEvent`s are kept apart from counted `Listen`s. The ListenBrainz-compatible and Audioscrobbler ingress makes chorus the hub. Listens are keyed by text (`MessyKey`) and linked to recordings with an explained `Match`. A per-account outbox forwards them; each person can have any number of scrobble accounts, each a protocol (ListenBrainz or Last.fm) at an address, so a self-hosted Koito or Maloja sits next to listenbrainz.org ([REFACTOR-scrobble-accounts.md](REFACTOR-scrobble-accounts.md)). See [PLAN.md §2](PLAN.md) and [design/SCROBBLES.md](design/SCROBBLES.md).

Where the code is: the rules are pure functions in `chorus-domain` (`listen.rs`: `judge`, `counts_as_listen`, `same_listen`; `outbox.rs`: `Delivery::after`; `link.rs`). `chorus-store/src/scrobble.rs` stores plays, listens (dedup inside the write transaction), links and the outbox; `sink.rs` the accounts. `chorus-services::scrobble` holds `Scrobbles` (one per server, shared by every adapter: it also keeps "now playing"), the resolver and the outbox pass over the `ScrobbleSink` trait. Adapters: `chorus-lb` (`/1/`, `/2.0/`), `chorus-subsonic` (`scrobble`), `chorus-api` (`/api/plays`, `/api/listens`). The HTTP clients live in `chorus-providers` (one per account); `chorus-server::sinks::AccountSink` joins them to the core's per-protocol `ScrobbleSink`, with each account's credential sealed under the server key (`scrobble_account`, chorus-auth `seal`), and `chorusd serve` runs the outbox and now-playing tasks. `chorusd sink …` and `chorusd import …` manage accounts and histories. Likes (`like.rs`, `liked` table) and listen deletes travel the same outbox as typed jobs (`outbox::Job`, table `sink_job`).

## Identity and curation
One recording has many copies; editions group into release groups; artists have many names. Identity never comes from tags: tag keys, MBIDs and ISRCs are evidence, judged by pure rules (`chorus_domain::identity`), and every merge, split and edit is a journal event with an exact undo and a redirect for the merged-away id. Doubtful cases go to a quiet review inbox. See [design/IDENTITY.md](design/IDENTITY.md), [design/API-CURATION.md](design/API-CURATION.md), [design/MANUAL-EDITS.md](design/MANUAL-EDITS.md).

## Performance budgets
Checked by `chorus-perf` (a runner against the real release binary on a synthetic library of 100k tracks, not criterion: the budgets are about a whole process and HTTP as clients see it). Numbers and diagnoses: [design/PERF.md](design/PERF.md).

| Measure | Budget |
|---|---|
| Cold start | < 1 s |
| p99 API latency (LAN) | < 30 ms |
| First audio byte, direct | < 150 ms |
| First audio byte, transcoded | < 400 ms |
| RSS at 100k tracks | < 200 MB |

How: SQLite WAL with a single writer (a one-connection pool, [ADR 0008](adr/0008-single-writer-pool-and-offline-sqlx.md)) and a read pool opened up front; an in-memory search index (`chorus-search`, which replaced FTS5); a size+mtime fast-path scanner; HTTP Range on original files; disk caches for transcodes and cover art (embedded pictures first, then the folder image; thumbnails at five fixed edges; [design/COVER-ART.md](design/COVER-ART.md)), trimmed least recently used first. Planned in [PLAN.md §3.5](PLAN.md) but not built: `sendfile` for direct streams and AVIF/WebP thumbnails with immutable URLs [G-101]. The store and scanner in detail, with measurements on the real library: [design/STORE.md](design/STORE.md) (2,739 files indexed in 8 s cold; an unchanged rescan in 63 ms). The run on the final schema is ROADMAP step A7's perf half.

## Auth
Generic OIDC (Authelia first) or chorus's own passwords, with per-device API keys, derived Subsonic app passwords and HMAC-signed stream URLs. Deployment modes (`--auth-mode`): `local | oidc | oidc-gated | proxy-header`. Devices log in by native pairing or the IdP's device flow. See [design/AUTH.md](design/AUTH.md), [PLAN.md §6](PLAN.md) and [research/05](research/05-oidc-authelia-gate.md).

_Updated in session-001 — 2026-12-08._
_Updated in session-004 — 2026-12-08 (auth modes)._
_Updated in session-004 — 2026-12-08 (scrobbles)._
_Updated in session-004 — 2026-12-08 (scrobble forwarding wired)._
_Updated in session-004 — 2026-12-08 (likes and deletes)._
_Updated in session-005 — 2026-12-09 (chorus-wire)._
_Updated in session-009 — 2026-12-10 (scrobble accounts)._
_Updated in session-010 — 2026-12-10 (A7: crate map and data flows as built; the hexagonal rule as built; chorus-jobs a placeholder; perf section corrected: chorus-perf runner, chorus-search, sendfile and thumbnails not built)._
_Updated in session-012 — 2026-12-10 (services refactor: chorus-api and chorus-subsonic go through chorus-services, enforced by the dependency graph and tests/layers.rs)._
_Updated in session-012 — 2026-12-10 (synced lyrics: scanner, services, LRCLIB client and sweep)._
_Updated in session-012 — 2026-12-10 (the art cache: embedded cover art and thumbnails)._
_Updated in session-017 — 2026-12-11 (G-300 built: chorus-metadata)._

_Updated in session-017 — 2026-12-12 (chorus-metadata-sources)._
_Updated in session-013 — 2026-12-11 (discovery B1: the extractor sidecar, its updater and the stream providers in the crate map; services now depend on providers)._
_Updated in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (the asset model's dead code removed; a copy's origin follows its file)._
