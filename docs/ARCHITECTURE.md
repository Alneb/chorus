# Architecture

This page describes how chorus is built: its parts, how data flows between them, and the rules the code relies on. It is for
developers. The reasons behind the main decisions are in [adr/](adr/), and each subject has its own page in
[design/](design/), listed in the [index](INDEX.md).

## Overview

```
  OpenSubsonic and         scrobblers              web app          desktop, Android and
  Jellyfin players                                 (Svelte)         terminal apps
        │                      │                      │             (chorus-client-core)
        │                      │                      │                      │
        │ /rest, /jellyfin     │ /1/, /2.0/           │  /api and /api/events│
        ▼                      ▼                      ▼                      ▼
 ┌───────────────────┐  ┌─────────────┐  ┌───────────────────────────────────────┐
 │ chorus-subsonic   │  │ chorus-lb   │  │ chorus-api                            │  adapters
 │ chorus-jellyfin   │  │             │  │                                       │
 └─────────┬─────────┘  └──────┬──────┘  └───────────────────┬───────────────────┘
           ▼                   ▼                             ▼
 ┌───────────────────────────────────────────────────────────────────────────────┐
 │ chorus-services: scans, playback, scrobbles, Connect, playlists, search, …    │  use cases
 └───────────────┬───────────────────────────────────────────────┬───────────────┘
                 ▼                                               ▼
 ┌───────────────────────────────┐               ┌───────────────────────────────┐
 │ chorus-store: SQLite          │               │ chorus-providers: outside     │
 │                               │               │ services, stream providers    │
 └───────────────────────────────┘               └───────────────────────────────┘
```

- **One process, one database.** The server is a modular monolith: one binary, `chorusd`, and one SQLite file
  ([ADR 0001](adr/0001-modular-monolith-sqlite.md)).
- **The files are the truth of the library.** The database holds an index of them, which a scan can rebuild, and user data
  (listens, loves, ratings, playlists, the journal), which it cannot. Back up the database.
- **Adapters are thin.** Every API calls the same services, so a feature is available to all of them. An adapter has no
  dependency on `chorus-store`, and the test `crates/chorus-api/tests/it/layers.rs` fails when one reaches the store.
- **One definition of the native API.** `chorus-wire` holds its types. `chorus-api` serves them and derives
  [the OpenAPI document](api/openapi.json) from them, the web client is generated from that document, and
  `chorus-client-core` decodes the same types. See [OPENAPI](design/OPENAPI.md).
- **Public ids are UUIDs.** Row ids never leave the server. The id of a merged entity answers 308 with the one that remains.

## Crates

| Crate | Responsibility | Uses (chorus crates) |
|---|---|---|
| `chorus-domain` | Types and rules without IO: ids, names, credits, listens, the queue, shuffle, scopes, settings | none |
| `chorus-metadata` | Rules for metadata: normal forms, claims from sources, consensus. No IO ([METADATA](design/METADATA.md)) | domain |
| `chorus-search` | The search index in memory and its ranking. No IO ([SEARCH](design/SEARCH.md)); names in other scripts in Latin letters | none |
| `chorus-readings` | Japanese in Latin letters by its grammar, with a dictionary of 4 MB; for the server alone ([METADATA](design/METADATA.md#romanised-names)) | search |
| `chorus-store` | The SQLite schema, all queries, the single writer, the change log, merges and the journal ([STORE](design/STORE.md)) | domain, metadata, search, readings |
| `chorus-auth` | API keys, app passwords, signed addresses, passwords, OIDC, device pairing, sealed credentials ([AUTH](design/AUTH.md)) | domain, store |
| `chorus-providers` | Clients for ListenBrainz, Last.fm and LRCLIB, history importers, stream providers, and the supervisor and updater of the extractor ([DISCOVERY](design/DISCOVERY.md)) | domain |
| `chorus-metadata-sources` | Metadata sources, one Cargo feature each: MusicBrainz, the catalogue file, AcoustID, Cover Art Archive, Discogs, fanart.tv, ListenBrainz, Wikidata | domain, metadata, providers |
| `chorus-services` | The use cases: scans, playback and transcoding, scrobbles, Connect, playlists, search, discovery, downloads, covers, lyrics | domain, wire, metadata, store, auth, search, readings, providers |
| `chorus-wire` | The types of the native API and its events | domain |
| `chorus-api` | The native API under `/api`, the event socket, sign-in, signed media addresses ([API](design/API.md)) | domain, auth, services, wire |
| `chorus-subsonic` | OpenSubsonic under `/rest` ([SUBSONIC](design/SUBSONIC.md)) | domain, auth, services |
| `chorus-jellyfin` | The music part of Jellyfin's API under `/jellyfin` ([JELLYFIN](design/JELLYFIN.md)) | domain, auth, services |
| `chorus-lb` | Scrobbles from other apps: ListenBrainz under `/1/`, Last.fm 2.0 under `/2.0/` ([SCROBBLES](design/SCROBBLES.md)) | domain, services |
| `chorus-server` | The binary `chorusd`: start-up, wiring, background jobs, administration commands | all server crates |
| `chorus-client-core` | Everything a client does except drawing: API client, sign-in, local copy and sync, queue, player, offline music ([CLIENT-CORE](design/CLIENT-CORE.md)) | domain, wire |
| `authelia-login` | Signs in at an Authelia from a desktop program, with a password and a code or a USB security key. It knows nothing of chorus, and no crate uses it yet ([README](../crates/authelia-login/README.md)) | — |
| `chorus-tui` | The binary `chorus`: the terminal app ([TUI](design/TUI.md)) | client-core, domain, wire |
| `chorus-perf` | Performance measurements against the release binary ([PERF](design/PERF.md)) | domain, store, auth |

Outside `crates/`:

| Folder | Content |
|---|---|
| `web/` | The web app: Svelte 5, TypeScript ([WEB](design/WEB.md)) |
| `apps/chorus` | The desktop app and the older Android app: the web app in Tauri, over `chorus-client-core` ([APP](design/APP.md)) |
| `apps/android` | The Kotlin Android app: Compose screens over `chorus-client-core` through UniFFI ([ANDROID](design/ANDROID.md)) |
| `apps/phone-test` | A small app that tests background playback on a phone |
| `extract/` | `chorus-extract`, the Python helper that runs yt-dlp and ytmusicapi |

## How data flows

**A scan.** `chorus-services` walks a library directory and compares sizes and times, so unchanged files are not read again.
It reads the tags of changed files and writes them in batches. Identification then merges what is certainly the same and
opens review questions for what is not. Files that are gone are hidden, never deleted from the database. The search index is
rebuilt afterwards. See [IDENTITY](design/IDENTITY.md).

**A stream.** A client asks for a track. The server picks one copy: the user's pinned copy, then the user's copy rules, then
the best quality. It sends the original file with HTTP range support, a cached ffmpeg transcode, or a stream from a provider.
See [COPY-RULES](design/COPY-RULES.md).

**A listen.** chorus's own apps send play events, and other apps submit scrobbles. One rule decides whether a play counts.
The store removes duplicates and queues one delivery for each scrobble account of the user, and a background job sends them.
See [SCROBBLES](design/SCROBBLES.md).

**A change.** Every write records what it changed in the same transaction. Clients learn of it over the event socket and
fetch the difference. See [Sync](#sync-one-state-everywhere).

**A correction.** Edits, merges and splits are journal events that can be undone. See
[MANUAL-EDITS](design/MANUAL-EDITS.md) and [API-CURATION](design/API-CURATION.md).

## Type architecture: invalid states are unrepresentable

Where a type can rule out a mistake, chorus uses one, so that the mistake does not compile or cannot be stored. Files are in
`crates/chorus-domain/src` unless another crate is named.

| Mistake ruled out | How | Where |
|---|---|---|
| A release id used as a recording id | `Id<T>` and `Mbid<T>` carry the kind of entity | `id.rs` |
| A row id sent to a client | `Uid<T>` is another type than `Id<T>`, and wire types use only `Uid` | `id.rs`, `chorus-wire` |
| A malformed ISRC or barcode | Validated `Isrc` and `Upc` | `id.rs` |
| An outside id of unknown origin | `ProviderRef`, one variant per service and kind | `provider.rs` |
| A printed credit that differs from the credited artists | `ArtistCredit` derives its text | `credit.rs` |
| An artist with two primary names | `Aliases` holds exactly one | `credit.rs` |
| A file name that some file systems refuse | `SafeName`; its only constructor cleans the text | `name.rs` |
| Writing outside the library | `LibRoot::join(&LibPath)` is the only way to an absolute path | `path.rs` |
| A match without an explanation | `Match<T>` requires a `Why` | `why.rs` |
| Counting a seek as listening | `HeardMs` is produced only by `PlayAccumulator` | `time.rs`, `listen.rs` |
| A listen without an origin; forwarding an old import by accident | `ListenOrigin` and its `forwarded()` | `listen.rs` |
| An automatic link that replaces a person's | `LinkMethod::may_replace` | `link.rs` |
| Sending a delivered scrobble again | The `Delivery` state machine: `Sent` is final | `outbox.rs` |
| Remembering a temporary error as "no match" | `RetryClass` on every provider error | `retry.rs` |
| A token in a log | `Secret<T>` cannot be displayed or serialised | `secret.rs` |
| A route without an authorisation rule | `Authed<S>` extractors with typed scopes | `scope.rs`, `chorus-api` |
| A changed entity that never syncs | `Change` is matched exhaustively, with the visibility of each variant | `change.rs` |
| An enum spelled differently in SQL and JSON | `wire_enum!` holds one list of names | `wire.rs` |
| A stored "lossless" flag that disagrees with the file | Generated columns `copy.lossless` and `copy.pick_rank` | `chorus-store` |
| A synced write without a change-log entry | Writes are `WriteTx` methods that record their `Change` | `chorus-store`, `write.rs` |
| A merge that loses rows | A test compares the merge lists with the schema's foreign keys | `chorus-store`, `merge.rs` |
| SQL that does not fit the schema | `sqlx::query!`, checked when compiling | `chorus-store` |

## Sync: one state everywhere

Every write appends a `Change` to the change log in the same transaction. The event socket announces the newest sequence
number, and a client asks `GET /api/sync?since=<seq>` for what it missed. The answer holds only changes that the user may
see. The client then fetches the affected documents and stores them with the new sequence number in one transaction.

A client starts over with a full copy when its position is no longer in the log or belongs to another database. The log keeps
60 days, and at least the newest 50,000 changes. Shared data (the library) and private data (loves, ratings, playlists, the
queue, settings) use the same mechanism. See [SYNC](design/SYNC.md) and [MIRROR](design/MIRROR.md).

## Devices and Connect

Each client is a registered device with its own credentials. The queue lives on the server and has a version, so an edit
applies only to the version it was made for. The device that plays reports its state; the others show it and send commands.
See [CONNECT](design/CONNECT.md).

## Scrobbles

chorus stores raw play events and counted listens separately ([ADR 0005](adr/0005-scrobble-hub.md)). A listen keeps the text
it came with and is linked to a recording with a reason. A user can have several scrobble accounts, each with a protocol
(ListenBrainz or Last.fm) and an address, and each with its own deliveries. The rules are pure functions in `chorus-domain`,
storage is in `chorus-store`, and the resolver and deliveries are in `chorus-services`. See
[SCROBBLES](design/SCROBBLES.md) and [SINKS-IMPORTS](design/SINKS-IMPORTS.md).

## Identity and curation

A recording can have many copies; editions belong to release groups; artists can have many names. Tags, MusicBrainz ids and
ISRCs are evidence, not identity: pure rules judge them, and doubtful cases go to a review inbox. See
[IDENTITY](design/IDENTITY.md) and [METADATA](design/METADATA.md).

## Performance

`chorus-perf` measures these limits against the release binary, with a synthetic library of 100,000 tracks.

| Measure | Limit |
|---|---|
| Cold start | 1 s |
| API response, 99th percentile | 30 ms |
| First audio byte, original file | 150 ms |
| First audio byte, transcoded | 400 ms |
| Peak memory (PSS) | 256 MiB |

The main means are SQLite in WAL mode with one writer and separate readers
([ADR 0008](adr/0008-single-writer-pool-and-offline-sqlx.md)), a search index in memory, scans that skip unchanged files, and
size-limited disk caches for transcodes, covers and streams. See [PERF](design/PERF.md).

## Authentication

People sign in with a password, through OpenID Connect, or through a trusted proxy, depending on `--auth-mode`. Every app and
device has an API key of its own, and media addresses are signed. See [AUTH](design/AUTH.md) and
[ADR 0006](adr/0006-auth-oidc-gate.md).

## Limitations

- At 100,000 tracks, peak memory has been measured above its limit [G-029].
- Cover addresses are not derived from their content, so clients cannot cache them for good [G-101].
