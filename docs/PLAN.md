# chorus: the merged plan (v1 + v2 + v3 + v4)

_This is the working plan. v4 (approved 2026-12-08) is the body. §13 brings back everything from v1 and v2 that v4 had left out.
The originals are kept unchanged in [design/plan-history/](design/plan-history/): v1 (session c25864f3) and v4 (session c6fb2963).
v2 and v3 were drafts in between and are summarised in §13.5._

_Continues session c25864f3. Sources: five research passes on 2026-12-08:
- clients and frameworks;
- servers, scrobblers and recommenders;
- metadata, acquisition and CD;
- Alistral, Maloja, listendeck and Koito;
- OIDC and Authelia.

M0 saves them all in `chorus/docs/research/`._

## Context

Music is spread over pieces that don't fit together:
- Jellyfin + Finamp are slow, and Jellyfin's scrobbling is broken.
- coldstore holds the music pipeline (download, identify, tag, place, triage) inside a disc archiver.
- tuna, the TUI you like, duplicates coldstore. Its playback is odd because its queue lives twice, in tuna and in mpv's playlist, synced over IPC.
- Missing entirely: recommendations, radio, release radar, scrobbles you own, one state on every device, CD playback.

**chorus** is one AGPL-3.0-or-later system: the server, the TUI, web, desktop, Android and an Atlas capture plugin. The aim is the most complete self-hosted music
system to date, reusing compatible open-source code wherever it exists. **The base is designed first, so each client is mostly screens.**

**Your decisions so far:**
- Modular monolith; axum + sqlx + SQLite.
- Everything moves out of coldstore. tuna is retired.
- OpenSubsonic for third-party players. Svelte 5 for the web.
- Name: **chorus** everywhere.
- Scrobbles: **hub + raw play events**.
- Offline: **managed by chorus**.
- Discovery: **stream everything new**.
- Users: **just you, multi-user ready**.
- Radio: **mostly familiar, with a dial**.
- Alerts: **in the chorus apps**.
- Stats: **full stats + Wrapped**.
- Capture: **stream now, own on like**.
- Constraints: no Spotify Premium; yt-dlp runs with **QuickJS** (`--js-runtimes quickjs`), and PO tokens are not needed by default.

---

## 1. The experiences, end to end

**E1. Press play anywhere.** On the phone, TUI, web, desktop or Symfonium:
- you browse one library, the queue continues across devices, and likes are shared;
- any device can control another (**Chorus Connect**);
- offline, each client plays what it pinned plus a smart cache.

*How:* the change log + sync (§3.3), the Device/Session protocol (§3.4), and the player actor in client-core (§4).

**E2. It counts and it's yours.** Every play from every app lands in chorus, then goes to ListenBrainz and Last.fm. Edits happen in one place. Raw events feed radio and stats. *How:* §2.

**E3. Monday discovery.**
- The 21 ListenBrainz "created for" playlists plus chorus's own mixes appear by themselves as **stream-tier** playlists. Nothing is downloaded.
- A like promotes a track: its best source is fetched (lossless through slskd or Bandcamp when available, otherwise YT) → triage → library.
- Unliked streams leave no trace except listens and feedback.
- *How:* `discover` + `Asset::Remote` + Request(origin=Like).

**E4. Radio forever.**
- When the queue runs out, radio continues. The default is about 70 % familiar and 30 % new, with a **familiar ↔ adventurous dial**.
- A prompt box takes LB-Radio-style requests (`artist:(Burial) tag:(ambient)`), and text search too ("rainy jazz piano").
- Every track shows **why** it was picked. Skips and replays tune it. *How:* §5.

**E5. Hear → capture → play.**
- Atlas's capture box (desktop or phone) or the share sheet takes a link, or `♪ artist – title`. It becomes a stream-tier track at once, in a "Captured" playlist.
- `♪!` means "get it now". Otherwise a like downloads it.
- A capture that can't be found becomes an alert in the inbox.

**E6. Release radar.**
- Followed artists are starred artists plus your top listened ones.
- A new release appears in the in-app inbox and in a "Release Radar" playlist, streamed. You decide whether to own it.

**E7. Wrapped and stats.**
- Live charts by count and minutes, over any range.
- Streaks and obsessions, the listening clock, completion and skip rates.
- Monthly and yearly Wrapped, with shareable cards (listendeck-style, colours from the cover).

**E8. CD in the drive.**
1. chorus reads the disc ID → MusicBrainz → plays → scrobbles with MBIDs.
2. "Rip to library" makes a verified rip (AccurateRip/CTDB) → FLAC in `ORIGINALS/` + Opus in `Sync/`.

**E9. Triage and curation:** identify → review → tag → place, one album at a time. Designed from scratch at M5; coldstore's pipeline is one inspiration, not the template (owner, session 004: its quality is unknown).

---

## 2. Scrobbles in detail (hub + raw events)

**Two levels, never mixed up:**
1. **`PlayEvent`** (raw, append-only): `Started | Paused | Resumed | Seeked{from,to} | Ended{reason: Completed|Skipped|Stopped|Error}`.
   Each event has a position, device, session, monotonic seq and wall-clock time.
   Fed by our clients (client-core), by OpenSubsonic `scrobble(submission=false)` / `reportPlayback`, and by ListenBrainz `playing_now`.
2. **`Listen`** (derived): created when a play crosses the threshold, Last.fm/LB's rule of **≥ 50 % or ≥ 4 min, track > 30 s**,
   applied to *heard* time (seeks don't count). Maloja's split rule covers very long tracks.
   - External submissions (`submit-listens` `single`/`import`, Audioscrobbler) arrive already counted, as Listens with `origin = External{client}`.

**Ingress (the hub):**
- **Endpoints:**
  - ListenBrainz-compatible `/1/submit-listens`, `/1/validate-token`, `/1/user/{u}/playing-now`;
  - the Audioscrobbler 2.0 / legacy 1.2 paths;
  - OpenSubsonic `scrobble`.
- **Tokens:** each source gets its own scoped token (`scrobble` only), so you can see and revoke "Pano Scrobbler on the phone".
- **Clients:** Pano Scrobbler, Web Scrobbler and multi-scrobbler all point at chorus. **No app scrobbles to LB/Last.fm directly any more.**

**Identity and matching** (Koito's schema and Alistral's MSID idea):
- **Hash of the text:** every listen keeps its original text (`artist`, `title`, `release`, `duration`, the MBIDs submitted) and a **`MessyKey`**.
  The MessyKey is a hash of the normalised (artist credit, title, release), like ListenBrainz's MSID.
- **Linking:** a resolver links a MessyKey → `RecordingId`, using MBID → ISRC → library match → MusicBrainz search, with a `Confidence` and a `Why`.
  Fixing one link re-links every listen with that key (Alistral's `unlinked` / `wrong-mapping` tools become a UI page).
- **Names:** stored as **aliases** (`*_alias(source, is_primary)`), never as plain columns, so messy imported spellings merge cleanly.
- **Multiple artists:** credits are many-to-many with position and join phrase, MusicBrainz-style. Charts count every credited artist (Maloja).

**Dedup:**
- the key is `(user, messy_key or recording, listened_at ±30 s window)`, with a surrogate id, so two same-second listens are not lost as they are in Koito;
- multi-scrobbler's heuristics catch the same play reported by two sources (e.g. Symfonium and Pano).

**Egress, the outbox:**
- **The table:** `outbox(listen_id, sink, state, attempts, next_at, last_error: RetryClass)`.
- **The worker:** one per sink: ListenBrainz (batches of up to 1000 for imports), Last.fm (batches of 50, `updateNowPlaying`).
- **Errors are typed** `Transient | Permanent | Auth`, so a temporary error is never treated as final.
- **Idempotency:** we never resubmit something already accepted; sink acknowledgements are stored.
- **Edits and deletes:** sent to LB through `delete-listen`. Last.fm has no delete API, so the edit is recorded as local-only and you are told.
- **Loved tracks:** feedback is mirrored as LB feedback and Last.fm `track.love`.

**Imports** (Koito's importers, MIT, ported):
- ListenBrainz export, the Last.fm full history, Maloja export;
- Spotify Extended Streaming History, from the account-data download you request from Spotify; no API or Premium needed;
- each imported item is deduplicated against what's already there.

**What raw events give us:** skip and completion rates per track/artist (radio penalties), replays (a strong like signal), the listening clock,
"obsession" streaks, real minutes listened, and per-device history.

---

## 3. Server architecture (sound types, fast core)

### 3.1 Crates (hexagonal: services in the middle, adapters at the edge)
```
chorus-domain      pure types + rules (no IO, no async)
chorus-store       sqlx/SQLite: repositories, migrations, change log, single-writer
chorus-services    use cases: library, playback/sessions, listens, acquire, organize, discover, radio, radar, stats, cd
chorus-jobs        durable typed job queue
chorus-providers/  one crate per outside service, behind capability traits
chorus-auth        local accounts, OIDC, tokens, scopes, signed URLs
adapters (all call the same services, so a feature built once reaches every client):
  chorus-api       native API: JSON (+zstd) REST + WebSocket (events, Connect); OpenAPI (utoipa) → TS + Kotlin clients
  chorus-subsonic  OpenSubsonic (+ apiKey, sonicSimilarity, songLyrics, a `chorus` extension: tiers, why, requests)
  chorus-lb        ListenBrainz /1/ + Audioscrobbler ingress
chorus (bin)       wires everything; one binary, one SQLite DB, files on disk are the library's truth
```

### 3.2 Making invalid states unrepresentable (the type architecture)
| Concern | Type design |
|---|---|
| Ids | `Id<T>` with a phantom type (`Id<Recording>`, `Id<Release>`). They can't be swapped, and they are `Copy`, cheap integers. |
| MBIDs | `Mbid<T>` (uuid + phantom), so an artist MBID can never be passed where a recording MBID is expected. `Isrc`, `Upc` are validated newtypes. |
| Provider ids | `ProviderRef` enum: `Spotify(SpotifyId) \| Deezer(u64) \| Ytm(VideoId) \| Bandcamp(Url) \| …`. Exhaustive `match`. |
| Credits | `ArtistCredit(Vec<CreditPart{artist: Id<Artist>, credited_as, join}>)`, the MusicBrainz model. The display string is derived, never stored. |
| Names | `Alias{text, source: AliasSource, primary: bool}`, at most one primary per entity (enforced by a DB constraint plus a constructor). |
| Paths | `LibRoot` + `LibPath` (relative, validated, made of `SafeName` FAT-safe parts, within the 255-character budget). An absolute path is **only** `LibRoot::join(LibPath)`, so nothing can escape the library or produce an unsafe name. |
| Lossy/lossless | `Codec` enum → `AudioClass::{Lossless, Lossy}` derived from it. `encode_opus(src: LosslessFile)` only accepts the lossless type, so "never re-encode lossy" is a compile error. |
| Tiers | `Asset` enum: `LocalFile{LibPath, Tree, Codec} \| Remote{ProviderRef} \| CdTrack{DiscId, u8}`. `Tier` is computed from assets and never stored. |
| Pipeline | Typestate: `Arrival → Identified → Approved → Placed`. `place()` takes an `Approved` value, so nothing unreviewed can be placed. |
| Matching | `Match<T>{target, confidence: Confidence(0..=1), why: Why}`. `Why` is required on every recommendation, match and generated item. |
| Time | `UnixMs`, `DurationMs`, `Position`, and `HeardMs` (time actually heard, not counting seeks); the listen rule is a function of `HeardMs`. |
| Errors | One `thiserror` enum per crate. Every provider error carries `RetryClass::{Transient, Permanent, Auth, RateLimited(until)}`, so retries are forced to classify. |
| Secrets | `Secret<T>`: no `Debug`/`Display`/`Serialize`, read from files, zeroised on drop. |
| Auth | Route extractors `Authed<S: Scope>` with scopes as types (`ScopeStream`, `ScopeAdmin`…). A handler without one doesn't compile, so no route is accidentally public. |
| Events | `Change` enum (exhaustive), and every variant maps to a sync payload. Adding an entity without its sync case is a compile error. |
| API DTOs | Kept separate from domain and DB rows (no row leaks). TS/Kotlin types are generated, so ids are *branded* in TS as well. |

### 3.3 Sync: one state everywhere
- Every write appends `change(seq, user, entity, id, op)` in the same transaction.
- Clients call `GET /api/sync?since=seq` and get compact deltas. The WebSocket pushes new seqs live.
- A client that has been offline for weeks catches up incrementally. If it is too far behind (compaction), it does a full snapshot.
- Per-user data (likes, playlists, play queue) and shared library data travel through one mechanism.

### 3.4 Devices, sessions and Chorus Connect
- Every client is a registered **Device** with a token, a name, capabilities (`can_play`, `can_cast`, `has_cd`) and a last-seen time.
- **Playback sessions:** the active device reports its state (track, position, queue version). Others subscribe over the WebSocket and can send
  commands (play, pause, seek, transfer). The queue lives on the server, versioned, so handing off between devices is atomic.
- This protocol is designed and tested in M1. The UI comes with each client.

### 3.5 Performance (the core must be fast)
- **SQLite:**
  - WAL mode, **one writer task** (all writes serialised through a channel, batched in transactions) plus a read-connection pool;
  - compile-time-checked sqlx queries, `STRICT` tables, covering indexes;
  - `mmap_size` set and memory-mapped reads;
  - prepared-statement cache.
- **Search:** SQLite **FTS5** (unicode61 with diacritics removed, plus a trigram table for typo tolerance) over aliases. Under 10 ms at 100k tracks.
- **Scanner:**
  - fast path on size + mtime, parallel tag reads (lofty on the blocking pool);
  - the `notify` crate for incremental updates;
  - batched upserts, the full rescan streaming instead of loading everything.
- **Streaming:**
  - direct files with HTTP Range (axum-range, kernel sendfile);
  - transcodes through ffmpeg, piped, with a **disk cache** keyed by `(file hash, profile)` and an LRU byte budget;
  - `timeOffset` seek;
  - next-track pre-transcode, so playback is gapless for clients.
- **Art:** thumbnails resized once into AVIF/WebP at 3 sizes, content-addressed, `immutable` cache headers, ETag.
- **API:** JSON with zstd/br compression; cursor pagination; ETags. The hot lists (albums, artists) are kept in memory and invalidated by the change log.
- **Analysis:** bliss and CLAP run as low-priority jobs (niced, limited concurrency). Vectors live in **sqlite-vec**, with an in-memory HNSW index built at start-up.
- **Budgets, tested in CI with criterion and a synthetic 100k-track library generator:**
  - cold start under 1 s;
  - p99 API latency under 30 ms on the LAN;
  - first audio byte under 150 ms direct, under 400 ms transcoded;
  - memory under 256 MiB at 100k tracks, measured as peak PSS. It was 200 MB RSS; the owner raised it on 2026-12-08 to make room for the in-memory search index ("a bit more of ram is a worthy sacrifice for speed"). See design/PERF.md.

### 3.6 Jobs and providers
- **Jobs:** a `JobKind` enum (Scan, Identify, Acquire, Transcode, Analyze, Import, SyncSink…). Each kind has its own concurrency limit and priority.
  Jobs are durable (they survive restarts), cancellable and report progress as events. Every stage logs a named step with an explanation.
- **Providers:**
  - **Capability traits:** `MetadataSource`, `ArtSource`, `LyricsSource`, `AcquireSource`, `SimilaritySource`, `ScrobbleSink`, `ReleaseFeed`, `LibraryImport`.
  - **One `HttpClient`**, grown from coldstore's `util/http.rs`, with: a per-host rate limiter (MB 1/s, Discogs 60/min, iTunes ~20/min), a TTL cache, a real User-Agent, and `RetryClass` on every error.
  - **A registry** that the settings UI renders: each provider's status, limits and last error.

---

## 4. client-core (Rust): every client is screens on top of it
- **What it contains:**
  - generated API client;
  - sync engine;
  - local SQLite mirror;
  - the **offline manager** (pins + a smart cache of recent and likely-next tracks within a byte budget; transcode profile per network);
  - queue model;
  - the **player actor**;
  - offline PlayEvent/Listen outbox;
  - Connect client;
  - CD reader (desktop).
- **The player actor** is the *only* owner of queue and playback state. The UI sends commands and receives state snapshots. This is the opposite of tuna's two queues.
- **`AudioBackend` trait:**
  - *Rust* (TUI/desktop): symphonia → a lock-free ring buffer → cpal. Decode-ahead gives gapless playback; it also does ReplayGain (ebur128), crossfade and EQ.
  - *Android:* Media3/ExoPlayer, driven through UniFFI.
- **Bindings:**
  - TUI: direct;
  - Tauri: commands and events;
  - Android: **UniFFI → Kotlin**;
  - web: the generated TS client, plus a small TS port of the player rules.

---

## 5. Recommendations and radio
1. **Candidates, gathered in parallel:**
   - co-listen from *our own* PlayEvents (sessions, replays);
   - sonic kNN (bliss vectors, plus CLAP embeddings);
   - the external graph: LB similar artists/recordings, Last.fm similar, Deezer related (cached);
   - tag overlap from MusicBrainz and LB.
2. **Scoring:** a weighted sum. The **dial** shifts the owned/new ratio and the external weight (LB-Radio easy/medium/hard).
   Penalties for recent plays, the skip rate and over-represented artists; a bonus for replays and likes.
3. **Constraints:** artist spacing, energy and tempo continuity (`findSonicPath`).
4. **Outputs:**
   - Instant Mix, `getSimilarSongs2`, `getSonicSimilarTracks` (Symfonium's Smart Flow uses it);
   - daily mixes; prompt radio (troi grammar reimplemented from its docs); text search.
5. **Pipeline style:** a radio is a pipeline of seed → candidates → filters → scorers → limiter (the Alistral/yumako_jams idea), so new radio types are just configurations.
   Every item carries its `Why`.

## 6. Authentication: OIDC plus the Authelia gate
- **Identity:**
  - generic OIDC with the `openidconnect` crate and discovery: Authelia first, but Keycloak, Authentik, Pocket ID and Kanidm work too;
  - users are linked by `(iss, sub)`, never by email; the `groups` claim becomes roles;
  - local argon2id accounts as a fallback, which can be turned off.
  - chorus registers through server-config's existing `homeserver.authelia.oidcClients` module.
- **IdP tokens are used only at login.** After that chorus issues its own tokens:
  - **web:** a BFF httpOnly session cookie;
  - **apps:** a per-device refresh token (stored hashed, rotated on use) plus a 15-minute access JWT with scopes and the device id;
  - **third-party:** a per-device, scoped OpenSubsonic `apiKey` for Subsonic apps, and a ListenBrainz token for scrobblers.
  - A "Devices & keys" page shows each device and lets you revoke it.
- **Flows:**
  - **web:** BFF (code + PKCE on the server);
  - **Tauri:** system browser + loopback `127.0.0.1` on a fixed port with PKCE (Authelia 4.39 needs an exact port);
  - **TUI:** **device code flow** (RFC 8628, supported since Authelia 4.39), with loopback as fallback;
  - **Android:** AppAuth + Auth Tab/Custom Tabs with a reverse-domain scheme (`ovh.homeserver.chorus:/oauth`), plus an HTTPS relay route for IdPs that reject custom schemes.
  - **Pairing:** a QR or short code pairs a new device from a signed-in session.
- **Deployment modes** (session 004, replacing the gate modes; built, see [design/AUTH.md](design/AUTH.md) §Deployment modes): `--auth-mode`
  - **`local`:** chorus's own username/password (argon2id); nothing in front.
  - **`oidc`:** OIDC login (any IdP); nothing in front.
  - **`oidc-gated`** (homeserver): OIDC login, *and* Authelia forward-auth on every path. chorus ignores `Remote-User`. Third-party apps come in over WireGuard or `apiBypass`.
  - **`proxy-header`:** only the gate; chorus believes `Remote-User` *only* from the trusted proxy's address and never on cross-site requests (the Navidrome 0.65 lesson).
  - Device API keys, derived app passwords and signed URLs work in every mode.
  - _Superseded: `gate = none | authelia | authelia-strict` with bypass locations for the app paths._
- **Streams:** stream and cover URLs are **HMAC-signed and expire**: `exp`, device and scope, revoked by rotating the device salt. That lets Media3, Chromecast and Android Auto fetch without headers. Query strings are stripped from access logs.

## 7. Clients

### 7.1 Android, what we chose and why
- **Stack:**
  - **Kotlin + Jetpack Compose with Material 3 Expressive**;
  - **Media3 `MediaLibraryService`** for background playback, MediaSession, lock screen, **Android Auto** browsing and **Cast** (`media3-cast`);
  - Media3's Compose UI components.
  - Media3 is what Android 17's stricter background-audio rules expect.
- **Logic:** all of it lives in client-core (Rust), compiled for `aarch64-linux-android` and bound to Kotlin with **UniFFI**: sync, offline manager, queue and player state, outbox, Connect.
  - Kotlin is a thin layer: Compose screens, the Media3 service (ExoPlayer plays the signed stream URLs or the offline files), and AppAuth.
  - The core tells ExoPlayer what to play next, and ExoPlayer reports PlayEvents back to the core.
- **Starting point:** fork **Subtracks v3**. It was rewritten in Compose, is GPL-3 (compatible) and is active. We keep its screens and navigation and replace its data layer with client-core.
  **Tempus** (GPL-3, the most complete open-source Android client) is the feature checklist: gapless, instant mix, Android Auto, Cast, UPnP, downloads.
- **Build:**
  - Gradle (needed for Compose and Media3, unlike Atlas's Gradle-less capture app);
  - `cargo-ndk` builds the `.so`, and a UniFFI bindgen step generates the Kotlin;
  - signing follows Atlas's keystore approach.
- **chorus-specific screens:**
  - Now Playing with colours from the cover, liner notes and why each track is here;
  - Connect device picker;
  - offline manager (pins, budget);
  - inbox (radar, captures, requests);
  - stream-tier badges, and like-to-own;
  - Wrapped cards; the radio dial and prompt.
- **Rejected:**
  - Flutter: audio_service isn't on Media3;
  - Tauri mobile: no Android Auto, and the webview is suspended in the background;
  - Slint/Dioxus mobile: no MediaSession;
  - Finamp fork: Jellyfin-first, Dart.

### 7.2 The others
- **TUI** (`chorus`, ratatui):
  - keeps tuna's look: art, FFT visualizer, lyrics;
  - adds key hints, a `?` overlay, a command palette and rebindable keys;
  - logs in with the device flow.
- **Web** (Svelte 5, stricter TS than Atlas, §8): our own UI, with the UX modelled on Feishin (GPL-3) and Aonsoku (MIT). Mist and NaviThingy (MIT) can be mined for code.
- **Desktop:** Tauri v2 wrapping the web UI, with client-core in Rust for audio, MPRIS, media keys, tray, offline, CD, casting and Discord presence.
  - Ladybird can't be embedded (alpha since 2026-11-23). Servo's Tauri runtime has stalled.
  - If WebKitGTK becomes a problem, Tauri 3's CEF runtime is the escape. Psysonic is the reference.
- **Atlas plugin:**
  - an `on = "capture"` hook: links or `♪`/`#music` captures → `POST /api/requests` with a capture-scoped token;
  - `♪!` means "get it now";
  - retried on `start` if chorus was down.
- **Third-party:** Symfonium, Feishin, Tempus, etc. keep working through OpenSubsonic + apiKey.

## 8. Strict TypeScript and design
- **TS:**
  - `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `noImplicitOverride`, `noPropertyAccessFromIndexSignature`, `noImplicitReturns`, no unused code, no unreachable code;
  - typescript-eslint `strict-type-checked` + `stylistic-type-checked` + `switch-exhaustiveness-check` + `no-floating-promises`;
  - no `as`, no `!`, no `any`; explicit return types on exports;
  - generated **branded ids** and tagged unions; `satisfies never` exhaustiveness checks; runtime validation at the boundary;
  - `svelte-check --fail-on-warnings`.
- **Design:**
  - Base: Atlas's `UI-STYLE.md` + fileparty's adaptation (hairlines, status bar, light/dim/dark themes).
  - Innovate around music: colours taken from the playing cover, a "liner notes" view, synced lyrics as a full screen, the queue as a timeline, Connect devices as a row of speakers, Wrapped cards.
  - **M0 design study** (Material 3 Expressive, Apple HIG music, Vercel guidelines, Refactoring UI, Feishin/Symfonium/Plexamp screens) → `docs/DESIGN-UI.md` + mock screens for you to react to before any UI code.

## 9. Integrations (status 2026-12-08, adjusted to your setup)
- **MusicBrainz + Cover Art Archive:** the primary identity source.
- **ListenBrainz:** sink, playlists, fresh releases, similar artists.
- **Last.fm:** sink, now-playing, similar, tags.
- **Discogs, Deezer** (ISRC, related artists, radio; no login), **iTunes Search**, **fanart.tv**, **Wikidata**, **AcoustID**:
  identification, metadata and art fallbacks.
- **Lyrics:** lrclib, plus NetEase/QQ word-synced lyrics (amll-lyric), stored as TTML or enhanced LRC.
- **Spotify (no Premium):**
  - the Web API's development mode now needs Premium, so **no API**;
  - instead: import the **account-data export** (library, playlists, extended streaming history);
  - Spotify links in captures are resolved through the public page/oEmbed title → ISRC via Deezer/MB → our tracks.
- **YouTube Music:** RustyPipe (search, artists, radio, lyrics) for the stream tier, and yt-dlp with `--js-runtimes quickjs` to download.
  PO tokens stay off unless 403s show up (an optional provider then).
- **Bandcamp** (purchases, coldstore code), **SoundCloud** (via yt-dlp), **slskd** (lossless).
- **TIDAL/Qobuz/Deezer rippers:** off by default; your decision.
- **Reuse with credit** (CREDITS.md; GPL-2.0-only code avoided):

  | Area | Source |
  |---|---|
  | OpenSubsonic types, tag model | nghe (AGPL) |
  | `.nsp` smart playlists, agents | Navidrome / gonic (GPL-3) |
  | Range streaming | Polaris (MIT) |
  | Listen schema and importers | Koito (MIT) |
  | Dedup, real-scrobble rules | multi-scrobbler (MIT) |
  | Splitting rules | Maloja (GPL-3) |
  | MSID, reports, radio pipelines | Alistral (MIT) |
  | Card designs | listendeck (GPL-3) |
  | Sonic analysis | bliss-audio (GPL-3) |
  | Text search | CLAP (CC0/Apache) |
  | Discovery fetch | Explo (MIT) |
  | Radar design | muspy (AGPL) |
  | YouTube Music | RustyPipe (GPL-3) |
  | Matchers | spotDL (MIT), Picard 3 (GPL-2+), OneTagger (GPL-3), beets plugins (MIT) |
  | Soulseek | slskd/soularr |
  | CD | cdtoc, discid, cd-da-reader, cyanrip/CTDB |
  | Desktop | souvlaki, mpris-server, rust_cast, rupnp, Snapcast, projectM |

## 10. Milestones

> **Reordered by the owner (2026-12-09, session 005).** After M3's client core:
> 1. **Base schema** (docs/design/IDENTITY.md): copies with provenance, including remote/cached ones; works and versions; artist relations; the merge journal; playlists (as files too: M3U8 + XSPF). Lands in the base migration **before the first deploy**, which waits for it.
> 2. **Discovery on the server**, the stream part of M8 pulled forward: YouTube Music, Bandcamp and SoundCloud search (merged and ranked), streaming, a size-capped cache.
> 3. **The TUI** (rest of M3), the first client with discovery.
> 4. Then web (M6) and the others; native Android stays late.
>
> **The working order, step by step, is in [ROADMAP.md](ROADMAP.md).**
>
> **Why:** the owner switches from Jellyfin + Finamp + YouTube Music only when one app does the owned library and streaming discovery together.
 (each ends tested, documented with ADRs, committed; sizes in sessions)
| # | Milestone | Size |
|---|---|---|
| 0 | Foundations: repo, all crates stubbed, domain types (§3.2) with property tests, ADRs, gate, CREDITS, `docs/research/`, homeserver media survey, **design study** | 3–4 |
| 1 | Server core: store, scanner, native API + OpenAPI clients, OpenSubsonic, streaming/transcode cache, **auth (OIDC, passwords, device keys, signed URLs, deployment modes)**, sync, devices/Connect protocol, perf harness | 10–14 |
| 2 | Scrobbles: PlayEvents, Listen rule, LB/Audioscrobbler ingress, resolver, outbox, imports (LB, Last.fm, Maloja, Spotify export). **Core done (session 004):** domain, schema `0002`, LB `/1/` + Last.fm `/2.0/` + Subsonic `scrobble` + `/api/plays` ingress, resolver v1, dedup, outbox state machine behind `ScrobbleSink`; see [design/SCROBBLES.md](design/SCROBBLES.md). **Forwarding wired (session 004):** LB/Last.fm clients and importers (`chorus-providers`), per-user accounts sealed under the server key (`0003`), the outbox and now-playing tasks in `chorusd serve`, `chorusd sink …` / `chorusd import …`, an e2e test against mock services. **Likes and deletes (session 004):** love/hate per recording (`0004`), Subsonic star/unstar/getStarred2, LB feedback + delete-listen ingress, Last.fm love/unlove, `/api/likes`, `DELETE /api/listens/{id}`, mirrored to LB feedback / Last.fm love and LB delete-listen as typed outbox jobs; e2e-tested. **Matching and link management (session 004, overnight):** the resolver's MusicBrainz step (off by default, `--musicbrainz`; thin rate-limited client, scoring from the ListenBrainz mapper/Picard/beets rules, per-text cache `0005`), Alistral-style unlinked/suspicious reports, manual link/unlink/keep-unlinked, resolve-now, on `/api/listens/*` and `chorusd listens …`; likes follow relinks and reach LB by MBID once linked. **Left:** `/api/sinks` + the settings page (M6), the owner's Last.fm API account, the open questions in SCROBBLES.md; Audioscrobbler 1.2 skipped | 4–6 |
| 3 | client-core + chorus TUI (replaces tuna). **Started (session 004, night):** prior art [research/07](research/07-m3-clients.md), designs [design/CLIENT-CORE.md](design/CLIENT-CORE.md) and [design/TUI.md](design/TUI.md) with open questions for the owner; built: the API client, the SQLite mirror + `/api/sync` engine, the player actor (FakeBackend) and the play-event outbox, tested against a real in-process chorusd. Then: keyset full copies, queue sync (intent replay, provisional), the Connect client (two-device hand-off tested); Opus decided (bundled libopus). **Next:** the symphonia+cpal backend (blocked on disk space, see CLIENT-CORE.md §AudioBackend), the offline manager, then the TUI screens once the owner answers | 6–9 |
| 4 | Providers + metadata + lyrics | 5–8 |
| 5 | Acquire/organize, **designed from scratch** (coldstore, beets, Picard, Lidarr… as inspiration only, not a port), requests, triage UI; coldstore's music code removed | 6–9 |
| 6 | Web player + full web UI + stats/Wrapped | 5–7 |
| 7 | Atlas capture plugin | 1–2 |
| 8 | Discovery (stream tier, like-to-own) | 5–8 |
| 9 | Radio/recommender | 6–9 |
| 10 | Release radar + inbox | 2–3 |
| 11 | Android (Subtracks fork + client-core via UniFFI + Media3) | 10–15 |
| 12 | Desktop (Tauri) + niceties + casting/Snapcast | 4–6 |
| 13 | CD playback + verified rip | 3–5 |
| 14 | Optional: Jellyfin subset, WASM plugins | 6–12 |

Total: about 75–110 sessions. After M1–M3 you already have a server for every player, owned scrobbles, and your own TUI.

## 11. Verification
- **Gate:**
  - `cargo test`, `cargo clippy --all-targets -- -D warnings`;
  - the OpenSubsonic conformance suite and ListenBrainz API contract tests;
  - strict TS, eslint, `svelte-check`;
  - Android `./gradlew check`;
  - the perf budgets (§3.5).
- **Real data:**
  - scan counts against `coldstore/docs/memory/bd-archive-music-library.md`;
  - your real LB/Last.fm history imported with matching counts and no duplicates;
  - the ytm corpus score ≥ 75/80 %.
- **Key checks:**
  - Symfonium and Feishin play with an apiKey.
  - Pano Scrobbler → chorus → LB + Last.fm, with the network pulled mid-way: one listen each, no duplicates.
  - A skip is recorded but is not counted as a listen.
  - Logins: TUI device flow and Android AppAuth against Authelia; `gate = "authelia"` works for the web, and the bypassed paths still need tokens.
  - A signed URL plays on Cast.
  - Offline TUI and phone flush their listens on reconnect.
  - Connect hands a queue from phone to TUI.
- **Deployment:** nothing is deployed to homeserver without your yes.

## 12. Still open (decide at the milestone)
- Android: Subtracks fork (recommended) vs our own Compose app from scratch (M11).
- Release radar: auto-own or stream only (current choice: stream + inbox).
- Disc audio ripping: moves from coldstore to chorus (M13)?
- Grey-area downloaders: off unless you decide otherwise.

---

## 13. Merged from the earlier plans (v1, v2, v3)

### 13.1 What OpenSubsonic already covers (v1)
Standard calls cover nearly everything, so third-party players get chorus's features with no client work:

| Feature | OpenSubsonic call |
|---|---|
| Synced lyrics | `getLyricsBySongId` (the songLyrics extension: LRC with timestamps). Fed from coldstore's lyrics code (`.lrc`, embedded tags, lrclib). |
| Radio / endless autoplay | `getSimilarSongs` / `getSimilarSongs2`, which Symfonium and Feishin call for "instant mix" and autoplay; also `getSonicSimilarTracks` (sonicSimilarity extension). |
| Discovery playlists, release radar | Served as ordinary playlists (`getPlaylists`), refreshed by the server. |
| Likes and follows | `star` / `unstar`. Starring a song promotes it out of trial; starring an artist means you follow them, which feeds release radar. |
| Own scrobbles | `scrobble` (now-playing and submission). |
| Resume on another device | `savePlayQueue` / `getPlayQueue`. |
| Artist pages, top tracks | `getArtistInfo2`, `getTopSongs` (from ListenBrainz/Last.fm data). |

What needs our own UI: inbox triage, download requests, reviewing discovery, settings and stats. None of that is player work.

### 13.2 Reusing AGPL code: the obligations (v1)
Our project is AGPL-3.0-or-later, so we may copy code from AGPL-3.0, GPL-3.0 and permissive projects. In return we must:
- keep their copyright and licence notices on files we copy;
- list every source in `CREDITS.md` (as fileparty's `NOTICE` does);
- mark files we modified;
- give the source to anyone who uses the server over a network.

Before copying from any project, check its exact licence. Code with no licence, GPL-2.0-only code and non-commercial licences are excluded.
We **take parts, we don't fork** the server: nghe uses Postgres and its own conventions, so we copy its Subsonic types and handler logic where useful and keep coldstore's proven axum + SQLite + `util/http.rs` patterns.

### 13.3 coldstore's settled rules, carried into chorus (v1)
_Session 004: M5 is designed from scratch, so these are candidates to re-check at M5, not commitments._
- **Never re-encode lossy files.** Opus 128 is made only from lossless sources, and the lossless file stays in `ORIGINALS/` (now enforced by the `LosslessFile` type, §3.2).
- **Never move existing files.** The 326 messy tracks get their tags fixed in place.
- **FAT32/exFAT-safe names** within a 255-character path budget (`SafeName`, §3.2).
- **Only one function builds yt-dlp command lines** (coldstore's `ytdlp.rs`, guarded by a test). That test moves with it.
- **Fingerprinting is only a fallback.**
- coldstore's DB rows (`music_track`, `music_dup`, `music_job`, `music_bandcamp_fetched`) and `music_*` settings move in through a one-time import.
  Afterwards a coldstore commit deletes its music routes and updates coldstore's docs and TASKS.
- The "derive job" (Opus copies in `Sync/` for every lossless file in `ORIGINALS/`) becomes a chorus job.
- tuna's ListenBrainz-sync mistakes we fix (spec: `coldstore/docs/TASKS.md:1900-1952`, §157g):
  - P0: check duration and artist on every match;
  - P0: never cache a temporary error as "no match";
  - P1: key the cache on the recording ID;
  - P1: check whether the library already has the track;
  - P2: playlists point at local tracks, not YouTube URLs.

### 13.4 Deployment (v1)
Deployment follows server-config's model:
- one file, `services/apps/chorus.nix`, using `homeserver.services.chorus`, with `services/apps/jellyfin.nix` as the template for a public service with its own login;
- **gate mode** `authelia` (§6). This replaces v1's plain `vhost.authelia = false`: the web UI sits behind Authelia, while the app paths bypass it and use chorus tokens;
- an OIDC client through `homeserver.authelia.oidcClients`;
- fail2ban and a fence, `egress = internet`;
- the music library `/srv/music` mounted read-write.

**Nothing is applied to the server without your explicit yes.**

### 13.5 The answers given in v2 and v3, kept for reference
- **Dioxus and WASM.** Dioxus draws with HTML/CSS (in the browser on the web, in the system webview on the desktop), so it can look as good as Svelte.
  WASM is fast at computing, but every screen update goes through a JavaScript bridge, so a Dioxus web UI isn't faster than Svelte and loads more first.
  The real costs are a younger ecosystem and slower builds. iced and gpui are hard to make look polished.
  → Svelte 5 with stricter-than-Atlas TypeScript, plus Tauri for the desktop.
- **Thin client vs shared core.** Both play locally and work offline. The difference is *where the client logic lives*:
  - in a thin client, the offline cache, queue, playback and pending scrobbles are written inside each app;
  - with a shared core, they live once in `client-core`, and every client (TUI, desktop, Android) is screens on top of it.
  We chose the shared core.
- **Atlas capture.** It uses Atlas's `on = "capture"` plugin hook (`atlas/docs/guides/PLUGIN-API.md`) and its share target on the phone.
  Atlas's BACKLOG item "what is on screen in YT Music / Spotify" feeds the same hook.
- **Ladybird.** No. Its first alpha came out on 2026-11-23 and it has no embedding API.
- v3 first wrote down the architecture base, the reuse map and the Android choice. v4 refined all three, so v3 is fully contained in this document.

### 13.6 Key files to reuse (v1, extended)
| What | Where |
|---|---|
| Music subsystem design and rules | `coldstore/docs/design/MUSIC-SUBSYSTEM.md`, `MUSIC-UI-REDESIGN.md` |
| Music code to study (M5 is designed from scratch) | `coldstore/backend/src/music/**` (`acquire/*`, `identify.rs`, `discogs.rs`, `tags.rs`, `naming.rs`, `placement.rs`, `dedup.rs`, `lyrics.rs`, `art.rs`), `coldstore/backend/src/music.rs` |
| HTTP helper (keys over stdin, never on the command line) | `coldstore/backend/src/util/http.rs` |
| YouTube Music helper (to be replaced by RustyPipe) | `coldstore/runtime/music/ytm_helper.py` |
| Search-quality regression test | `coldstore/tools/music-ytm-corpus.py` |
| Library counts for sanity checks | `coldstore/docs/memory/bd-archive-music-library.md` |
| Old tuna | `~/Projects/apps/tuna/src/{sync,lyrics,metadata,media,audio,mpv}.rs`, `docs/memory/` |
| UI rules and tokens | `atlas/docs/guides/UI-STYLE.md`, `atlas/ui/`, `fileparty/docs/REFACTOR-atlas-ui.md` |
| Capture hook API | `atlas/docs/guides/PLUGIN-API.md`, `atlas/docs/guides/CAPTURE.md` |
| Deployment | `server-config/modules/service.nix`, `docs/MODULES.md`, `services/apps/jellyfin.nix` |

_Updated in [session-001](memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M5 from scratch, M6↔M7 swapped)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (deployment modes)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M2 core status)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M2 forwarding wired)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M2 likes and deletes)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M2 matching and link management)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M3 started)._
_Updated in [session-004](memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M3 progress)._
_Updated in [session-005](memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (milestones reordered by the owner)._
