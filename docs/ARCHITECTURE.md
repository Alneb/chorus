# chorus architecture

_The living description of how chorus is built. The plan ([PLAN.md](PLAN.md)) says what we build and in which order.
This file says how it fits together and why. Decisions are recorded one per file in [adr/](adr/)._

## Shape

```
                 ┌───────────── clients (screens only) ─────────────┐
 Symfonium,      │  chorus TUI   Tauri desktop   Android    web UI  │   Atlas capture
 Feishin, …      │      └─────── chorus-client-core ──────┘   (TS)  │   plugin
   │             └──────────────────────┬───────────────────────────┘       │
   │ OpenSubsonic        Pano, Web      │ native API + WebSocket            │ /api/requests
   ▼                     Scrobbler ─┐   ▼                                   ▼
┌───────────────┐   ┌──────────┐   ┌─────────────────────────────────────────────┐
│chorus-subsonic│   │chorus-lb │   │                 chorus-api                  │  ← adapters
└──────┬────────┘   └────┬─────┘   └────────────────────┬────────────────────────┘
       └────────────────┴────────────┬─────────────────┘
                                     ▼
        chorus-services (use cases) ── chorus-jobs ── chorus-auth ── chorus-providers
                                     │
                             chorus-store (SQLite, change log, single writer)
                                     │
                     chorus-domain (pure types and rules; no IO)
```

- **Hexagonal.** Adapters never touch the store; they call services. A feature built once
  (a radio, a lyric source, a like) therefore appears in every client, third-party ones included.
- **One wire vocabulary.** `chorus-wire` holds the native API's bodies and event-socket messages
  (DTOs). chorus-api serves them and derives its OpenAPI document from them; chorus-client-core
  decodes the same types, so a renamed field breaks the client's build, not a user. It depends only on
  serde and chorus-domain (utoipa behind a feature), so it builds for Android. See
  [design/CLIENT-CORE.md §Wire types](design/CLIENT-CORE.md).
- **Modular monolith.** One binary (`chorusd`), one SQLite file. The **files on disk are the
  library's truth**: the database is an index plus user data, and a rescan rebuilds the index.
  User data (listens, likes, playlists) is exportable in ListenBrainz's format.
- **Binaries:** `chorusd` (crate `chorus-server`) is the server; `chorus` (crate `chorus-tui`) is the terminal
  client and CLI ([ADR 0002](adr/0002-binary-names.md)).

## Type architecture: invalid states are unrepresentable

Every row names a mistake that **does not compile** in chorus, and the module that makes it so.

| Mistake made impossible | How | Where |
|---|---|---|
| Release id used as a recording id | `Id<T>` with a phantom entity type | `chorus-domain/src/id.rs` |
| Artist MBID used as a recording MBID | `Mbid<T>`; nil UUID refused | `id.rs` |
| Malformed ISRC/UPC; UPC vs EAN spelling mismatch | validated `Isrc`, `Upc` (stored as EAN-13) | `id.rs` |
| "External id" strings of unknown origin | `ProviderRef` enum, one variant per service and kind | `provider.rs` |
| A Deezer/Discogs id treated as a stream | `PlayableRef` is the only content of `Asset::Remote` | `asset.rs` |
| Stored display credit drifting from the credited artists | `ArtistCredit` derives its display; never stored | `credit.rs` |
| Two "primary" names, or losing an old spelling | `Aliases` keeps exactly one primary; demoted names are kept | `credit.rs` |
| A FAT-illegal filename reaching the phone | `SafeName` (only constructor sanitises; property-tested) | `name.rs` |
| Writing outside the library | `LibRoot::join(&LibPath)` is the only absolute path | `path.rs` |
| Re-encoding a lossy file | the encoder takes `LosslessFile`, obtainable only for lossless codecs | `audio.rs` |
| A stored tier disagreeing with the files | `tier_of(&[Asset])` derives it | `asset.rs` |
| Placing an unreviewed track | typestate `Arrival → Identified → Approved → Placed` | `pipeline.rs` |
| A recommendation or match without an explanation | `Match<T>`/`Pick<T>` require a non-blank `Why` | `why.rs` |
| A seek counted as listening | `HeardMs` is produced only by `PlayAccumulator`; the rule takes `HeardMs` | `time.rs`, `listen.rs` |
| A client over-reporting position | heard time capped by wall time + 2 s | `listen.rs` |
| A resent play event counted twice; events judged out of order | `judge` sorts by `EventSeq` and drops repeated seqs; the store keys events by (play, seq) | `listen.rs`, chorus-store `scrobble.rs` |
| A listen without an origin, or an import forwarded to Last.fm | `ListenOrigin` (Played{device}/External{client}/Imported{source}); `forwarded()` is false for imports; schema CHECKs tie origin to its columns | `listen.rs`, `0002_scrobbles.sql` |
| A weak automatic link overwriting a better or manual one | `LinkMethod::may_replace` (manual always wins; others only by higher confidence); `Link` needs a `Match` with a `Why` | `link.rs` |
| A delivered scrobble sent again | `Delivery` state machine: `Sent` is terminal (`after`/`release` keep it); `settle` never updates a sent row; `sink_ack` excludes it from claims | `outbox.rs`, chorus-store `scrobble.rs` |
| A transient error cached as "no match" | `RetryClass` on every provider error; only `Permanent` is cacheable | `retry.rs` |
| A token in a log | `Secret<T>`: no Display/Serialize, Debug prints `***`, zeroised | `secret.rs` |
| A route without an authorisation requirement | `Authed<S: RequiredScope>` extractors (M1) over typed scopes | `scope.rs` |
| An entity whose changes never sync | exhaustive `Change` with per-variant visibility | `change.rs` |
| An enum spelled one way in SQL, another in JSON; a schema CHECK behind the enum | `wire_enum!`: one list of names; a store test inserts every `ALL` value | `wire.rs`, chorus-store tests |
| A write that changes synced data without a change-log row | repository writes are `WriteTx` methods that `record` their `Change`; `commit` appends them in the same transaction | chorus-store `write.rs` |
| SQL that doesn't match the schema | `sqlx::query!` checked at compile time (offline data in `.sqlx/`, checked by the gate) | chorus-store |

## Sync (one state everywhere)
Every write appends a `Change` row in the same transaction. Clients call `GET /api/sync?since=<seq>`,
and the WebSocket pushes new sequence numbers live. An offline client catches up incrementally. If its
cursor is older than the compaction horizon, it does a full snapshot. Shared data (library) and private
data (likes, listens, playlists, queue) use the same mechanism, filtered by `Change::visibility`.

## Devices and Chorus Connect
Each client is a registered device with capabilities. The active device reports its player state, and
others subscribe and send commands (play, pause, seek, transfer). The queue lives on the server with a
version number, so a handoff between devices is a compare-and-swap on that version.

## Scrobbles
Raw `PlayEvent`s are kept apart from counted `Listen`s. The ListenBrainz-compatible and Audioscrobbler
ingress makes chorus the hub. Listens are keyed by text (`MessyKey`) and linked to recordings with an
explained `Match`. A per-sink outbox forwards them to ListenBrainz and Last.fm. See [PLAN.md §2](PLAN.md)
and [design/SCROBBLES.md](design/SCROBBLES.md).

Where the code is: the rules are pure functions in `chorus-domain` (`listen.rs`: `judge`, `counts_as_listen`,
`same_listen`; `outbox.rs`: `Delivery::after`; `link.rs`). `chorus-store/src/scrobble.rs` stores plays,
listens (dedup inside the write transaction), links and the outbox. `chorus-services::scrobble` holds
`Scrobbles` (one per server, shared by every adapter: it also keeps "now playing"), the resolver and the
outbox pass over the `ScrobbleSink` trait. Adapters: `chorus-lb` (`/1/`, `/2.0/`), `chorus-subsonic`
(`scrobble`), `chorus-api` (`/api/plays`, `/api/listens`). The HTTP clients live in `chorus-providers`
(one per account); `chorus-server::sinks::AccountSink` joins them to the core's per-service `ScrobbleSink`,
with each user's credential sealed under the server key (`sink_account`, chorus-auth `seal`), and
`chorusd serve` runs the outbox and now-playing tasks. `chorusd sink …` and `chorusd import …` manage
accounts and histories. Likes (`like.rs`, `liked` table) and listen deletes travel the same outbox as
typed jobs (`outbox::Job`, table `sink_job`).

## Performance budgets (enforced from M1 with criterion on a synthetic 100k-track library)
| Measure | Budget |
|---|---|
| Cold start | < 1 s |
| p99 API latency (LAN) | < 30 ms |
| First audio byte, direct | < 150 ms |
| First audio byte, transcoded | < 400 ms |
| RSS at 100k tracks | < 200 MB |

How: SQLite WAL with a single writer (a one-connection pool, [ADR 0008](adr/0008-single-writer-pool-and-offline-sqlx.md)) and a read pool; FTS5 search; a size+mtime fast-path scanner;
sendfile for direct streams; a disk cache for transcodes; content-addressed thumbnails. Details in
[PLAN.md §3.5](PLAN.md). The store and scanner in detail, with measurements on the real library: [design/STORE.md](design/STORE.md)
(2,739 files indexed in 8 s cold; an unchanged rescan in 63 ms).

## Auth
Generic OIDC (Authelia first) or chorus's own passwords, with per-device API keys, derived
Subsonic app passwords and HMAC-signed stream URLs. Deployment modes (`--auth-mode`):
`local | oidc | oidc-gated | proxy-header` (homeserver: `oidc-gated`).
See [design/AUTH.md](design/AUTH.md), [PLAN.md §6](PLAN.md) and [research/05](research/05-oidc-authelia-gate.md).

_Updated in [session-001](memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (auth modes)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (scrobbles)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (scrobble forwarding wired)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (likes and deletes)._
_Updated in [session-005](memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (chorus-wire)._
