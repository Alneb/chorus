# Discovery (phase B): streams, the catalogue, and real discovery

Design only (session 013, 2026-12-11). Nothing in this document is built; the work is registered
in [GAPS.md](../GAPS.md) as G-007, G-035, G-036, G-082, G-142 and G-160 to G-189 (§Registered
gaps). The prior-art survey and every measurement cited here are in
[research/13-discovery.md](../research/13-discovery.md). **Phase B is built after the debt step**
(ROADMAP's order); it is designed now so the debt and shuffle work don't paint it into a corner.

## The owner's decisions (2026-12-11, three rounds)
Every answer, as given. The rest of this document applies them.

- **Purpose: all four.** Replace Spotify for songs we don't own; find new music; fill holes in the
  library; play from Atlas captures.
- **Sources:**
  - streaming and search from **YouTube / YouTube Music, SoundCloud and Bandcamp**;
  - **Spotify as metadata only**, taken from the **Anna's Archive Spotify scrape**, never from the
    Spotify API.
- **The catalogue:**
  - queried **remotely** if that is viable. It isn't (measured, research/13 §6), so the fallback
    applies: import **popularity ≥ 1**;
  - the dataset is **converted outside chorus** by a one-off script, and chorus imports the
    prepared file.
- **No charts** ("charts are terrible, we need real ways of discovering music"). Real discovery is
  all of:
  - our **own taste-based recommender**;
  - the **artist graph** (MusicBrainz relationships, ListenBrainz similar artists);
  - **new releases from liked artists** (release radar);
  - **human curation** (ListenBrainz users with similar taste, editorial, blogs, Bandcamp tags);
  - "more, there must be something on the internet": the survey's additions are in §Discovery.
- **Import the ListenBrainz personalised playlists** (Weekly Exploration, Weekly Jams…) the way
  tuna's F8 does.
- **The stream cache** size is a config, **default 25 GB**; **pins sit outside the cap**.
- **A song we own (pin / like-to-own) is downloaded into the normal music library**, not kept in a
  cache.
- **Subsonic apps:** remote results are **opt-in per device**.
- **No YouTube Music account.** We build our own system; an account integration maybe later, as a
  separate piece [G-188].
- **yt-dlp and ytmusicapi:** automatic update + test + rollback. The owner recalled the Rust
  `yt-dlp` crate; it was surveyed (research/13 §5): its idea is taken, the crate is not.
- **Ranking:** catalogue-only results are **greyed**; **owned first on ties** ("I guess").
- **Listened but not owned:** the stream is **looked up on play**.
- **Remote entries in `.m3u8`:** the provider URL as the location line, plus a `remote=` key on
  the chorus comment line (the owner wrote it `#EXTCHORUS;remote=`; see §Playlist files).
- **The search-quality check** is live runs by hand, with the recorded answers replayed in the
  gate.
- **Search quality is a priority.** It must rise **above the 75–80 % of the earlier ytm corpus
  work**. That is a target and its own work item: better ranking from duration, album, version
  words, artist aliases and catalogue ISRC evidence.

Earlier decisions this design respects:
- **Streamed songs in the library:** a streamed song shows in a user's library only when that
  user liked it, starred it or put it in a playlist (session 009).
- **Copies:** remote, cached and owned copies are copies of one recording; `copy.kind` is
  `local | cached | remote | cd` (schema, phase A).
- **"Done" means server + native API + client-core + TUI**, plus Subsonic where the protocol has
  a call; the web from phase D (session 012).
- **Writing to the library is allowed when settings enable it**; read-only mode stays an option
  (2026-12-11).
- **Non-commercial models and data** may be used only as optional, user-fetched pieces, never
  bundled (2026-12-09).
- **DESIGN-UI innovation 7:** every generated item carries its *why*.

## Contents
1. [Goals, non-goals, success measures](#goals)
2. [Architecture](#architecture)
3. [Data model](#data-model)
4. [Providers and the extractor sidecar](#providers)
5. [Extractor updates: test, swap, roll back](#extractor-updates)
6. [Remote hits, materialising and streaming](#remote-hits)
7. [The stream cache and owning a song](#stream-cache)
8. [The catalogue (Spotify metadata)](#catalogue)
9. [Merged search and ranking](#merged-search)
10. [Search quality: target and work item](#search-quality)
11. [Discovery: sources, the recommender, surfaces](#discovery)
12. [ListenBrainz personalised playlists](#lb-playlists)
13. [Fill holes, listened-not-owned, Spotify CSV, captures](#holes)
14. [Playlist files: remote entries](#playlist-files)
15. [API, client-core, TUI, Subsonic, web](#surfaces)
16. [The plan: B0–B12](#plan)
17. [Tests](#tests)
18. [Failure modes and legal notes](#failure-modes)
19. [Questions for the owner](#questions)
20. [Registered gaps](#registered-gaps)
21. [What discovery needs from metadata and gives back](#metadata-contract)

<a id="goals"></a>
## 1. Goals, non-goals, success measures

**Goals:**
- one search box over the library, the catalogue and three stream providers, with owned music
  first;
- play anything found, with no account;
- keep what you like, as real files in your library;
- discovery that learns from *your* signals and explains itself;
- the providers' breakage contained: one provider down never breaks search or playback of
  anything else.

**Non-goals for phase B:**
- charts;
- a YouTube Music account [G-188];
- acquiring lossless or purchased copies (M5, G-035's acquisition half);
- training audio models;
- redistributing any Spotify data.

**Success measures (checked at the end of the phase):**

| Measure | Target |
|---|---|
| Search quality on the corpus (§10) | top-1 correct **> 95 %** for tracks, ≥ 90 % for releases, 0 confident-wrong (the baseline was 55–67 % top-1 and 75 % found for tracks, 58–80 % for releases; owner, 2026-12-11: above 95 %) |
| Merged search, first answer (library + catalogue) | ≤ 150 ms p95 |
| Merged search, providers | stream in within a 1.5 s deadline |
| Time to audio for a remote hit | ≤ 3.5 s p95 cold (resolve 2.1–3.1 s measured, plus the first bytes); ≤ 300 ms when pre-resolved or cached |
| An extractor update | canary-tested before the swap; a failed update leaves the old version serving; a bad release is rolled back within the watch period |
| Discovery | every recommended item carries a reason; at least four independent sources feed the Discover view; no chart anywhere |

The phase's "done when" (from ROADMAP, kept): a search from the API finds a song on all three
services next to the owned library; playing one caches it; it goes into a playlist next to an
owned song, and the playlist file has both.

<a id="architecture"></a>
## 2. Architecture

```text
            TUI / web / Subsonic apps
                      │  /api/discover/*, /api/requests, /api/captures, search3 (opt-in)
             ┌────────┴─────────┐
             │ chorus-api       │  chorus-subsonic
             └────────┬─────────┘
                      │ svc()
   ┌──────────────────┴───────────────────────────────────────────────┐
   │ chorus-services::discover                                        │
   │  search (merge, cluster, rank) · hits (sign, materialise)        │
   │  stream (proxy, tee, URL cache) · cache (LRU, pins) · own        │
   │  requests · holes · lb_playlists · radar · graph · curation      │
   │  recommend (generators → ranker → diversity) · extractor (sup.)  │
   └───┬──────────────┬─────────────────┬──────────────────┬──────────┘
       │              │                 │                  │
 chorus-store   chorus-catalogue   chorus-providers    chorus-server
 (chorus.db)    (catalogue.db,     stream::{ytmusic,   (schedules: radar,
                 read-only)        youtube, soundcloud, LB playlists,
                                    bandcamp}          updater, eviction)
                                   lb, musicbrainz,
                                   lastfm, feeds
                                        │ JSON lines over stdio
                                 ┌──────┴────────────┐
                                 │ chorus-extract    │  Python: yt-dlp (library)
                                 │ (sandboxed)       │  + ytmusicapi + yt-dlp-ejs
                                 └───────────────────┘  JS: QuickJS
```

### Crates and what each owns
- **chorus-domain:** the pure types and rules:
  - `ProviderId` (an enum: `YtMusic | YouTube | SoundCloud | Bandcamp`, matching the schema's
    `copy.provider` values);
  - `StreamRef` (built as `stream::StreamRef`; the name `ProviderRef` was taken, and the owner
    approved the rename): a newtype per provider, validated: an 11-character video id, a
    numeric SoundCloud id, a Bandcamp item URL;
  - `HitId` (signed, §6);
  - `Version` (a typed version word: `Studio | Live | Remix | Edit | Remaster | Instrumental |
    Acoustic | Demo | Karaoke | Cover | Unknown`);
  - the stream matcher (§10);
  - `Candidate` with a mandatory `Why`;
  - `CandidateSource` (an enum, §11);
  - `ExtractorHealth` (`Ok | Degraded { warnings } | Broken { error }`);
  - `CacheBudget` (a byte count that refuses 0).
- **chorus-providers:**
  - `stream::StreamProvider` and one adapter per provider; the adapters for YouTube Music,
    YouTube and SoundCloud talk to the sidecar through `extract::Client`;
  - Bandcamp search is direct HTTP;
  - the ListenBrainz additions: `createdfor`, `playlist/{mbid}`, `similar-users`,
    `fresh_releases`, CF recommendations, labs similar artists, `lb-radio`;
  - the MusicBrainz additions: release-group browse, artist relationships;
  - Last.fm similar (optional);
  - `feeds` (RSS/Atom/JSON feeds, Bandcamp tag and fan pages);
  - `stream::sponsorblock` (G-256): SponsorBlock behind the `stream::skips::SkipSource` port,
    beside the YouTube code, its category names private there (owner, session 017); chorus-domain
    has only the general model (`skip::{SkipKind, SkipSegment, skip_target}`).
- **chorus-catalogue** (new): reads `catalogue.db` (§8) and holds its own read-only pool. It
  answers lookups by ISRC, Spotify id and UPC, gives FTS5 candidates, and runs the import. It is
  a crate of its own so its large-table code and tests compile apart, and chorus.db's store never
  sees it.
- **chorus-services::discover:** every rule that touches both databases or a provider. The
  adapters reach it only through `svc()`; `tests/layers.rs` already enforces that.
- **chorus-server:** the schedules (§11, §5) and the cache eviction pass.
- **chorus-wire / chorus-api / chorus-subsonic:** DTOs and routes (§15).
- **chorus-client-core::discover** and the TUI's Discover view (key 5, a placeholder today).

### The Python boundary
`chorus-extract` is a small Python package in the repository (`extract/`).
- **Lifetime:** chorusd starts it as a long-lived child, with JSON lines over stdin and stdout and
  one request id per line.
- **Requests are typed:** `search`, `resolve`, `album`, `artist`, `watch`, `explore`, `health`,
  `version`. The Rust side has a `Request` enum and a `Response` enum, so an unknown kind is a
  compile error on our side and a typed error on theirs.
- **It holds:** one `YoutubeDL` object per worker thread, built from **one** `ydl_options()` (the
  coldstore rule: one command builder), and one `YTMusic()` without auth.
- **Sandbox** (systemd-run or bwrap, whichever the deployment has and works; the container image
  ships bwrap, but inside a container bwrap can't mount `/proc`, so there the container itself is
  the sandbox):
  - no access to the library, the database, `server.key` or the user's home;
  - a writable cache directory only;
  - network on;
  - a memory cap (1.5 GB; a process past it is restarted and its requests asked again, not counted as a failure: 2026-12-14, a whole album played at once passed 1 GB), a per-request timeout (10 s resolve, 5 s search), and a restart by the
    Rust supervisor on a crash or a hang.
- **It never downloads files itself.** It returns stream URLs and metadata. chorusd fetches the
  bytes (§6), so every byte of the library and cache is written by Rust, under the store's rules.
- **Warnings are data:** every yt-dlp WARNING is returned with the answer, and the supervisor
  classifies them into `ExtractorHealth::Degraded`. The measured silent failure (research/13 §4:
  exit 0, warnings only) is the reason.

<a id="data-model"></a>
## 3. Data model

Phase A's schema already has most of what phase B needs:
- `copy.kind = 'remote' | 'cached'`, `copy.provider`, `copy.provider_ref`, the
  `copy_one_per_stream` unique index;
- `library_dir.role = 'stream_cache'`;
- the provenance values `stream`, `stream_cache`, `download`, `capture`;
- playlists of kind `external` (with `source_uri`) and `generated` (generators `captured`,
  `release_radar`, `discover`, `daily_mix`);
- `playlist_entry.hints` for unresolved entries;
- `external_id`, `artist_relation`, `tag`/`genre`.

Until the first deploy, `0001_schema.sql` still changes in place (the owner's rule), so the
additions below go there.

**New tables in chorus.db** (all additive; listed in the merge reference lists, so merging
recordings or artists moves their rows):

| Table | Holds | Notes |
|---|---|---|
| `request` | one row per "I want to own this": `user_id`, `recording_id`, `origin` (`like | pin | capture | want | manual | hole`), `state` (`open | downloading | owned_stream | owned_proper | cancelled | failed`), `copy_id` of the result, timestamps, the last error | G-035's queue half. Closed automatically when a local copy appears; unliking cancels an open, unfulfilled one |
| `catalogue_link` | `recording_id`, `sp_track` (the catalogue's track rowid and Spotify id), `method` (`isrc | text`), `confidence`, `features` (JSON) | links chorus recordings to the catalogue; exact links also go to `external_id` (namespaces `spotify`, `isrc`) |
| `artist_similarity` | `from_artist`, `to_artist` *or* an unowned artist by MBID/provider id, `source` (`lb_session | ytm_related | lastfm | catalogue_genre | catalogue_cocredit | bandcamp_fans`), `score`, `fetched_at` | **built as `artist_edge`** ([REFACTOR](../history/REFACTOR-discovery-unified.md) §4: keyed by MusicBrainz id, because most neighbours are not in the library); similarity is **not** a relation: `artist_relation` stays factual (MusicBrainz kinds). `catalogue_cocredit` is built as relation `shared_songs`, source `catalogue` |
| `discover_feed` | per user: a curation source (`rss | bandcamp_tag | bandcamp_fan | station | lb_user`), its address, enabled, last fetched | the human-curation sources the user subscribed to |
| `discover_item` | per user: a candidate recording or release from any source, with `source`, `why` (JSON, mandatory), first seen, the user's outcome (`played_through | skipped | liked | hated | dismissed`) | the recommender's memory: what it showed, why, what happened |
| `extractor_env` | each installed extractor environment: versions (`yt-dlp`, `ytmusicapi`, `yt-dlp-ejs`), installed at, canary result, state (`candidate | active | previous | failed | held`) | one `active` row (partial unique index) |

**Not stored:**
- **remote search hits** (stateless, §6);
- **resolved stream URLs:** in memory, until `expire` minus 10 minutes;
- **provider search answers:** an in-memory LRU of 10 minutes.

**Per device:** `device.settings` gains `subsonic_remote_results: bool` (default false), read
through the existing settings keys checked in Rust.

**Typed rules that make mistakes compile errors:**
- `Candidate::new(source, why, target)`: a candidate without a reason can't be built (DESIGN-UI
  innovation 7).
- `Request` transitions are a `match` over `(state, event)`, so no transition can be forgotten.
- `HitId` can only be made by `HitSigner` (it holds the server key), so a client can never get the
  server to fetch an arbitrary URL (no SSRF through "materialise").
- `CatalogueMatch` is evidence and has no path to becoming an identity: the identity code accepts
  `RecordingFacts`, which the catalogue can't produce.

<a id="providers"></a>
## 4. Providers and the extractor sidecar

```rust
// chorus-providers::stream (sketch)
#[async_trait]
pub trait StreamProvider: Send + Sync {
    fn id(&self) -> ProviderId;
    async fn search(&self, q: &SearchQuery, kinds: KindSet) -> Result<Vec<RemoteHit>, ProviderError>;
    async fn resolve(&self, r: &ProviderRef) -> Result<Resolved, ProviderError>;   // URL, format, expiry
    async fn album(&self, r: &ProviderRef) -> Result<RemoteAlbum, ProviderError>;
    async fn artist(&self, r: &ProviderRef) -> Result<RemoteArtist, ProviderError>; // incl. related
    async fn health(&self) -> ProviderHealth;
}
```

| Provider | Search | Resolve | Format served | Notes |
|---|---|---|---|---|
| YouTube Music | **native Rust InnerTube client** (`stream::innertube`, p50 390 ms; session 014), ytmusicapi in the sidecar as the fallback; filtered `songs`, `albums`, `artists` pages | yt-dlp in-process: first only as the clients its own list says need no JavaScript (`visionos` in December 2026; 2 requests, ~1 s), then its default for what those can't play (6 requests, p50 2.6 s with deno), never after a bot check or a rate limit, whose session is thrown away (an age check, by contrast, is the song's and pauses nothing) (a URL cache until 10 min before expiry) | Opus 251 (~135 kbps, webm), served untouched | always the filtered pages: unfiltered rows lack album and duration |
| YouTube | yt-dlp `ytsearchN:`, the last tier only | same | Opus 251 | uploads that aren't on YouTube Music (rips, live sets); ranked below songs |
| SoundCloud | its search API through yt-dlp's extractor in the sidecar (0.2–0.35 s warm, B2) | in-process (0.7–1.2 s) | AAC 160 over HLS, remuxed to `.m4a` with `-c copy` | key on the numeric track id |
| Bandcamp | direct HTTP `bcsearch_public_api/1/autocomplete_elastic` (0.37 s) | native: the track page's `data-tralbum` (1.1 s); yt-dlp as the fallback | MP3 128 | the stream is a preview-quality copy; a purchase is the real one (M5) |

- **Speed** (session 014, measured in [research/19](../research/19-stream-speed.md)): search is
  native Rust first (no Python start, no queue behind resolves: 8 concurrent searches p50 0.96 s
  against the sidecar's 2.7 s); resolve stays in yt-dlp (the JS challenge and the page are the
  cost, and they churn). Resolved URLs are cached until 10 minutes before they expire, two
  resolves of one id share a call, and the sidecar and the
  native client warm up at boot. PyO3 and the Rust `yt-dlp`/`youtube_dl` wrappers were measured
  and rejected (the wrappers are 1.0–1.6 s slower per resolve).
- **Isolation:** each adapter has its own circuit breaker (3 failures in 60 s → open for 5
  minutes, then half-open). An open breaker drops the provider from merged search with a
  `ProviderStatus` in the answer, so the client can show "SoundCloud unavailable". It never
  becomes an error for the whole search. The shared extractor's own trouble (a restart, a full
  queue, a request that never started: `Busy`) counts against no provider's breaker: one restart had opened all of them at once
  on the live server. The supervisor queues requests for the sidecar's workers and restarts it only
  when a ping goes unanswered too, or its answer shows every worker stuck (REFACTOR-backend-feedback.md
  §3). A half-open probe whose caller gave up after the provider was asked counts as a failure.
  Playing has a breaker of its own beside the catalogue's (search, albums, artists): YouTube asks for
  a sign-in at single videos while its search goes on answering, and neither stops the other.
- **YouTube's budget** (`stream::budget`, every number at its top): YouTube and YouTube Music see one address, which
  other programs at home use too, so their searches, resolves and the updater's canary share one budget. Somebody
  waiting is served evenly, 1 call a second after a burst of 5. What nobody waits for gets 100 calls an hour
  (downloads, the next song), chorus's own look-ups 40 of them, and neither gets any once an hour had 250. After a bot
  check or a 429 all of that pauses for 30 minutes, then an hour, up to 8; plays are tried again one at a time after
  1, 2, 5, 15 and 30 minutes, until one works. The pause and the counts survive a restart
  (`extract/youtube-budget.json`), and Server > Outside services shows them. A download put off this way is no try of
  the song's; a look-up isn't started, so no song is written off as not found. A search no longer resolves its top
  song ahead, and a queue only its next one.
- **Part of an answer:** when only some providers answered a song's search and the answers decide
  nothing, the song isn't written off as "not found": it is kept as failed and asked again a day later.
- **Rate:** one bucket per provider (YouTube Music 5 req/s, the others 2 req/s), shared by every
  user, so a discovery job can't starve interactive search. Interactive requests take priority
  over jobs.

<a id="extractor-updates"></a>
## 5. Extractor updates: test, swap, roll back

The owner asked for automatic updates with a test and a rollback. The design is "A/B slots for a
Python environment" (research/13 §5).

1. **Layout:** `<data>/extract/envs/<yt-dlp>-<ytmusicapi>-<ejs>/` (one venv each) and
   `<data>/extract/current` → the active one. The container image also ships a baseline
   environment, read-only: the floor when nothing else works.
2. **Check:** a daily job, and at once when the canary or the live health turns `Broken`. It asks
   PyPI's JSON API for the newest versions of `yt-dlp`, `yt-dlp-ejs` and `ytmusicapi`. yt-dlp's
   nightly build is used only when the extractor is `Broken` and no newer stable set mends it (owner,
   2026-12-16): it goes through the same steps, and the next stable release newer than it takes over.
3. **Install:** download the wheels, **check each against the SHA-256 PyPI publishes** (a missing
   digest is a failed install, unlike the `yt-dlp` crate's optional check), and install into a
   new venv with `--no-deps` from a pinned constraints file (their dependencies are pinned in the
   repo and bumped by Dependabot).
4. **Canary**, run against the new environment *before* the swap. It runs in a second sidecar
   process, beside the live one:

   | Probe | Passes when |
   |---|---|
   | YouTube Music `search("Radiohead Karma Police", filter="songs")` | a row with that title, the artist, an album and a duration within 3 s of 264 s |
   | YouTube resolve of a long-lived public video | an Opus format with a URL; a ranged GET of the first 64 KiB answers 206 |
   | SoundCloud resolve of a long-lived public track | an HLS AAC format |
   | Bandcamp resolve of a long-lived public track | an MP3 URL that answers 206 |
   | warnings | zero WARNING lines classified as degrading (the n/sig solver, "falling back", missing formats) |
   | latency | each probe within 2× its recorded baseline |

   The probe targets are listed in a config file, so a deleted video is swapped without a
   release. A probe that fails on **both** the old and the new environment counts as the
   target's fault, not the update's: it is reported, not used to block.
5. **Swap:** an atomic symlink rename, then a graceful restart of the sidecar: drain in-flight
   requests for up to 10 s; resolves already done keep their URLs.
6. **Watch:** for 30 minutes after the swap, the live error and degraded rates are compared with
   the previous environment's last day. A rate above twice the old one, or any `Broken`, means
   an **automatic rollback** to `previous`, and the new environment is marked `failed`. That
   version is not retried until a newer one exists.
7. **Keep two:** `active` and `previous`, plus a `held` one if pinned; older ones are deleted.
8. **Hold:** an admin can pin the active environment (`chorusd extract hold`), which stops
   automatic updates and shows a notice.
9. **Every step logs** a named stage (`check`, `download`, `verify`, `install`, `canary`, `swap`,
   `watch`, `rollback`) with the versions. The admin API shows the history (`extractor_env`). A
   failed canary or a rollback raises a server alert to clients through G-033's alert event.

<a id="remote-hits"></a>
## 6. Remote hits, materialising and streaming

**Hits are stateless.** A search result from a provider becomes a `RemoteHitDto` whose id is:

```text
HitId = base64url( provider:key | kind | title | artists | album | duration | year | issued_at ) + "." + hex(HMAC-SHA256(server key, "remote-hit")[..20])
```

It carries everything needed to give the hit a place in the library, so a client can't invent
songs, and expires after 24 h. Only playable rows (`song | video | upload`) have one. No row is written
for a hit nobody touches.

**Materialising.** On **play, like, star, add to a playlist, pin, or a scrobble of it**, the hit
becomes rows, in one write transaction:
1. Verify the signature.
2. **Match it against existing recordings:**
   - by the catalogue's ISRC when the hit maps to a catalogue track (§8);
   - else by `name_key` of title and artist plus duration within 3 s, through
     `identity::judge_recordings`.
   - A sure match attaches a new `copy(kind=remote, provenance=stream, provider, provider_ref)`
     to that recording. A doubtful one creates a new recording and a review item, as the scanner
     does.
3. With no match: create the artist(s), release, and recording from the hit's metadata.
   - YouTube Music songs carry an album and a year.
   - SoundCloud and Bandcamp uploads become a release of type `single` unless an album is known.
   - `external_id` gets the provider ids.
4. The unique index `copy_one_per_stream` makes this idempotent: materialising the same hit twice
   returns the same copy.
5. A materialised remote recording shows in a user's library only when that user liked, starred
   or playlisted it (session 009).

**Streaming** (closes G-007's remote half):
- **Route:** `GET /stream/copies/{id}` for a remote copy resolves the URL: the in-memory cache
  first, else the sidecar.
- **Fetch:** it fetches the bytes from the provider with ranges, **tees** them into the stream
  cache (§7), and streams them to the client.
  - Opus/webm and MP3 are served **untouched**. SoundCloud's HLS AAC is remuxed to `.m4a` with
    `-c copy`. Nothing is re-encoded.
  - The transcoding path that already exists handles a client that asked for another codec.
- **Seeking before the tee has the range:** a ranged request to the provider.
- **URL expiry:** an expired URL during playback is re-resolved transparently; the 6 h expiry is
  measured.
- **As built (B3, session 017):** see [§B3 as built](#b3-as-built); the tee is B4's.
- **Pre-resolve:** the next 2 queue items and the top 3 remote hits of a search are resolved
  ahead, which brings the measured 2–3 s resolve off the critical path.
- **Skipping non-music parts [G-256]:** `Guarded::with_skips` asks a `SkipSource` about a YouTube
  video while it resolves it (2 s at most) and caches the segments with the URL. A failure is
  logged and the stream plays whole; it is not retried until the URL expires. `--sponsorblock`
  (`CHORUS_SPONSORBLOCK`) turns it on; off by default, since the data is CC BY-NC-SA. Only the
  first 5 hex characters of the video id's SHA-256 are sent. `GET
  /api/library/tracks/{id}/skips` gives them; client-core's player asks when a track is
  `streamed` and jumps by `skip::skip_target`, each part once per play (going back plays it). A
  skip to the end lands 0.5 s before it, so the track ends by itself and stays gapless.
- **Apps get YouTube's streams by themselves where they can [G-450]:** CLIENT-LOOKUPS.md. The server then
  resolves none ahead for them.
- **Covers for lists from a source.** A list from MusicBrainz or the catalogue file has no provider
  picture: a MusicBrainz release group's front cover comes from the Cover Art Archive through the same
  signed `/cover/found` token (owner, 2026-12-14), a catalogue album or artist from the catalogue
  file's own image tables (CATALOGUE.md §4; Spotify's image host only), and only an album neither has
  a picture for gets a provider's, when the day's shelf is prepared (one album search, background).
  See COVER-ART.md §Streams.
- **The codec of a stream is a guess until it plays.** A remote copy is made with its provider's
  usual codec (YouTube Music and YouTube Opus, SoundCloud AAC, Bandcamp MP3) and
  `copy.codec_known = 0`; the first stream of it records what the provider actually sent, from the
  response (`note_stream_quality`), and sets the flag. Clients show the provider alone until then
  and never state the guess as fact (owner, 2026-12-14: "it says MP3 by default and then it
  changes to the actual codec").
- **Listened-not-owned and catalogue-only entries** have no stream until played. On play, the
  merged search runs for that one entry (§9), the best stream above the auto-accept threshold is
  materialised, and playback starts. Under the threshold, the client gets the candidates to pick
  from (owner: "stream looked up on play").

### Visiting songs
A streamed song is out of the library's lists (it has no file here) and, in every other way, a song like
the rest (the owner, 2026-12-13: "everything else we use the providers to give a seamless
experience"). It is simply not `owned` (below); nothing marks it as hidden.

- Their pages open (song, copies, lyrics, album, artist), and they count in recently and most played.
- Lyrics, MusicBrainz, the catalogue and the picture sources are asked about them as about owned songs.
  Until 2026-12-13 each of these left them out, because they read "hidden" as "not interesting".
- MusicBrainz is asked as soon as the song gets its place, not when the sweep comes to it.
- The year shown is the edition's own, else the album's first (`release_group.first_date`): MusicBrainz may
  list several equal editions of a streamed album, and then no edition is chosen, only the album.
- Their release is **partial** (`Query::partial`): one streamed song of a sixteen-track album can't reach
  the three agreeing tracks that prove an owned album. The service's own album title, the artist, and
  every streamed song agreeing in title and length are enough; anything less links nothing, and nobody
  is asked about it.

How loud a stream is, the sweep measures from the server's own kept copy [G-361]: a song sounds as its service
sends it until it was played once. A server that keeps no played songs never measures one.

Not built: an album for a song
whose service names none, such as a YouTube video [G-362].

### Reachable, owned, hidden [G-363]

One flag (`hidden`) used to carry three facts. They are separate (owner, 2026-12-13):

| Fact | Means | Who reads it |
|---|---|---|
| **hidden by a person** | a `user_override` says so | everything: the song answers nowhere but in the hidden list |
| **reachable** | it has a row and nobody hid it | its own page, search, Loved songs, playlists, history, the clients' mirror |
| **owned** | a file of it is here (`recording.owned`, `release.owned`, `artist.owned`) | Albums, Artists, Songs, Genres, shuffle of the library |

- A loved stream is reachable and not owned: it is under Loved songs, in playlists and in the
  history, and no library list names it. This **replaces** the earlier rule that a kept stream joins
  the library's lists.
- Who keeps `owned`: indexing a file sets it, and `settle_library` takes it back when the last file
  goes. Who keeps `hidden`: a person's edit, and for an album or artist whose every song is hidden,
  `settle_library`. Nothing else writes either.
- Search on the server names what can be played; the whole library and the mirror hold the rest.
- Two people don't fill each other's library: a stream is in nobody's lists, and who loves or saves
  it sees it under their own marks [G-310].
- `owned` goes out on recordings, releases and artists, and the mirror keeps it. Without it a client
  would either list streams among the albums or lose loved ones, since it drops what is not sent.
- An album is owned when at least one of its songs is. Its page still shows the **whole** album:
  missing songs play from a provider [G-176], and one button saves the album.
- A song whose file is gone stays reachable. It plays from a provider only when title, artist, version
  and length agree, with a small mark; otherwise the person is asked.
- A heart never downloads. Downloading is an explicit act of its own [G-168, G-175], built in
  session 020 (below).

### Saving an album
The button on an album's page. Its songs with a known stream get their place at once, the others are
looked for in the background and only sure answers are taken; details in
[REFACTOR-discovery-unified.md §7b](../history/REFACTOR-discovery-unified.md). A saved album without files is loved
and not owned, so it is under Loved albums and not among the library's own.

<a id="stream-cache"></a>
## 7. The stream cache and owning a song

**The cache** (built, `chorus-services` `discover/stream_cache.rs`) [G-167]:
- **Location:** `stream-cache/` beside the database: plain files named after their stream's id. The
  store knows nothing of them. An earlier design had `copy(kind=cached)` rows; they were dropped,
  because a stream's content doesn't change under its id, so the file's name says everything and a
  deleted file needs no repair.
- **Fetched once, heard meanwhile:** the first listener starts one fetch into a `.part` file, which
  every listener reads while it grows. Somebody who jumps more than 512 KiB ahead of the file is
  served by the provider directly, and so is the rest of a file that stopped growing. Only a whole
  file becomes an entry (a rename); a restart deletes the halves.
- **Size:** the server setting `stream_cache_gb`, **default 25** (owner); 0 keeps nothing new. A change
  counts at once.
- **Eviction:** least recently played first, after each write and hourly.
- **Pinned** songs lie in `stream-cache/pinned/`, **outside the limit** (owner): those somebody loves,
  has in a playlist or on a loved album, and those waiting to be downloaded. An hourly pass moves
  files in and out.
- **Not kept:** streams in pieces (HLS), and answers whose length isn't known.

**Owning a song = a real file in the library** (owner: "should be DOWNLOADED INTO THE NORMAL
MUSIC LIBRARY, not kept in a cache") (built, `downloads.rs`, `download.rs`, `naming.rs`) [G-168, G-175]:
- **Trigger:** a person's click (a song's menu, “Download” on a playlist, “Download the rest” on an
  album, which saves the album first); or a love, for those who switched on `like_owns` (per user,
  off by default). It takes the curate scope: the files land in everybody's library.
- **The list** is the table `download` (migration 0007), one row per song: `waiting` → `filed` →
  `done`, or `failed` with the reason. A failure that may pass is tried four times, ten minutes apart.
  A folder that isn't there, a full disk or one chorus may not write to is no try †: it is looked at before
  anything is fetched, and the song waits until it is mended.
  Cancelling a waiting one takes it off; one being filed finishes and its file is removed; a `filed`
  row can't be taken off before its scan.
- **The audio** comes from the cache, else it is fetched through it. ffmpeg copies the stream into its
  usual container without re-encoding (`original`: Opus `.opus`, AAC `.m4a`); a chosen format
  converts it when the container/codec differs (`opus` 160 kbps, `m4a` AAC 256 kbps, `mp3` 320 kbps;
  the Downloads page and format pickers state what each costs). **Refused:** a file whose length is
  off by more than 5 s or 2.5 % (a cut answer, a wrong song).
- **The place** is the setting `download_pattern` (default
  `{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}`) under the setting
  `download_dir` (an existing folder inside a library directory; unset is the first one).
  `chorus_domain::naming` parses and places the pattern (fields `source`, `albumartist`, `artist`,
  `album`, `title`, `year`, `disc`, `track`, `genre`; `[…]` dropped when empty; numbers padded
  `{track:02}`); `{source}` is the provider's folder (`YTMusic`, `SoundCloud`, …), and for an album that
  has downloads already, in any edition, the folder most of them are in †: its songs often come from
  several services, and it still is one folder. The reorganiser asks the same code (`downloads::place`),
  so a fresh download is never one to move. Names are safe on
  FAT (`SafeName`) and never hidden, the same name twice is numbered (`Intro (2)`), and no file is ever
  written over. Bandcamp streams go to `Bandcamp Streams/` (`Bandcamp/` holds purchases). `POST /api/downloads/preview` (admin) shows an
  example base path or why a pattern is refused; the Server page previews it as it is typed.
- **Format setting:** `download_format` is the server default when an ask names none (`original` by
  default); a request may name another. Settings are in `GET /api/admin/settings` (journaled and
  undoable like the rest).
- **The Downloads page** (web, curate): `GET /api/downloads` returns `read_only`, the queued rows
  (`waiting`, `filed`), history (`done`), failures with reason and attempts, the current download
  `now` (step `resolving`/`fetching`/`converting`/`filing`, bytes of total, elapsed time) and the
  default `format`. The event socket pushes `now` and says when to read the list again
  ([REFACTOR-downloads-live](../history/REFACTOR-downloads-live.md)). It shows elapsed time and a cancel button while live, retries a failure
  (`POST /api/downloads` with its recording and format), removes a row (`DELETE /api/downloads/{id}`)
  and clears `done` or `failed` rows (`POST /api/downloads/clear`). Rows link to the song's page. A
  read-only library shows why the queue waits. The TUI has no Downloads screen yet [G-420].
- **An artist's whole catalogue** [G-422] (web): "Download all their albums…" in the artist's menu asks
  first, with the counts, then asks for the streamed songs of the library's albums and saves and
  downloads each album, single and EP that isn't here. The page does it one album after the other, so
  the services aren't asked more than by somebody opening them; it stops when told to, when the page
  is closed, and after three failures in a row. Live albums and compilations are left out.
- **The tags** are the ones Picard writes: title, artists, album, date, numbers, first genre, the front
  cover, and the provider's address as the comment.
- **Stopped on the way** †: a file gets its name in one step that never writes over another, so nothing empty is
  left. When it had its name and that was not written down yet, the next try knows it by the address in its
  comment and takes it. Folders made for a song that never came go again. († = written on 2026-12-23, not
  compiled yet.)
- **One scan** follows when nothing is left to fetch; when it was stopped, another each hour, three at most †. The file finds its song by its tags; when the scan
  made another song of it, the two are merged with the evidence "the file was made from its
  stream", which a person can undo.
- **Read-only mode** can't write there, so the list waits and says why. The songs are pinned in the cache
  meanwhile.

**Stream loading feedback** (built, `stream_status.rs`, `/api/streams`, web player):
- While a streamed song loads, the server keeps an in-memory board per stream: `resolving` (asking
  the provider), `fetching` (bytes so far of the total when known; the stream's length or range),
  and `failed` with its reason (kept 120 s so a player that just saw the audio fail can read it).
  A stream leaves when its body ends or its client does; failures are per listener too.
- The event socket pushes the listener's own (`streams`); `GET /api/streams` answers them on request,
  and everyone's to an administrator ([REFACTOR-downloads-live](../history/REFACTOR-downloads-live.md)). While
  it waits for sound the web player shows “Asking <provider> where the audio is…”, “Fetching <bytes> of
  <total> (<n>%)…”, then the browser audio element's buffered percentage (“Buffering 42%”), or
  “Couldn’t play: <reason>” (also the notice when playback fails). The server's stream route and
  Subsonic's stream handler both feed the board. `Buffering %` from client-core's native player is
  not exposed yet, and the TUI does not read the board [G-421]; the phone asks for it (`loading`).

<a id="catalogue"></a>
## 8. The catalogue (Spotify metadata)

**Why it exists:**
- **Evidence for matching:** library ISRC → Spotify's exact title, album and duration, which
  match YouTube Music rows far better than messy tags.
- **Holes:** an album's full track list by UPC.
- **Listened-not-owned:** a scrobble's text matched to a real track.
- **Captures:** a Spotify link resolved locally.
- **Graph evidence:** genres, co-credits.
- A weak popularity prior.

It is **never identity and never a new-release source** (snapshot ends 2025-11).

**Remote or local:** remote querying was measured (research/13 §6). The Parquet files have one
row group per part, no page index, no bloom filters and unsorted keys, so an ISRC lookup reads
≈ 6.5 GiB and an artist + title lookup over the popular head ≈ 1.1 GiB. **Not viable.** So
(owner's fallback): **import popularity ≥ 1**.

**Prepared outside chorus** (owner: "converted outside chorus, a one-off script prepares it"):
- **The script:** `docs/scripts/catalogue-prepare.py` (Python + DuckDB + `regex`, run by the admin
  on any machine; tests in `docs/scripts/test_catalogue_prepare.py`). Built and run in session 013;
  the measured tiers are in [research/17](../research/17-catalogue-tiers.md).
- **How it reads:** DuckDB httpfs range requests for **only the needed column chunks** of each part
  (one row group per part, no page index: columns can be skipped, rows can't). Nothing large is
  stored: each part is filtered in memory and only the tier's rows go into a staging DuckDB file
  in the work dir, so the disk only holds the result (plus a few GB of staging).
- **Selecting the tier:** `tracks_ranking` is sorted by popularity: parts are read from 0 until the
  first part that ends below the tier (part 47 for ≥ 10, part 172 for ≥ 1); its rowids and names
  define the tier. Every tracks part is still read (the tier is spread over all rowids), so both
  tiers download about the same; only the output differs.
- **The rescue of new releases** (owner, 2026-12-11: "keep popularity-0 tracks released during the
  scrape window (March 2025 on) by artists with popularity >= 20"): Spotify's popularity lags, so
  an album by a known artist that came out while the scrape ran still reads 0 (research/17 §5: Wet
  Leg's album, scraped the day before its release). The ≥ 1 tier therefore also keeps the
  popularity-0 tracks whose album was released from the scrape's first month on and whose
  credited artists include one with popularity ≥ 20 (`--rescue-since`, `--rescue-artist-popularity`;
  on by default for tier 1 only, so ≥ 10 stays the light option). Which ranking parts to read is
  decided from their Parquet footer statistics (popularity min, release-date max: a few KB per
  part), then `rescue_*` stages fetch those tracks and their albums, credits, artists and genres.
  The rule is stored in the staging's config and the file's `meta` (`rescue_rule`,
  `count_rescued`). It is additive: it ran on the stagings built before it.
- **What it downloads** (measured, research/17): ranking head (3 columns), 10 small columns of every
  tracks part (≈ 7 GB, mostly the Spotify id), the needed albums' columns, track–artists, the
  credited artists, their genres.
- **Resumable:** every part is one DuckDB transaction with its `done` row; a crash or Ctrl-C loses
  only the parts in flight and a rerun with the same `--work` resumes. A staging file belongs to one
  tier and part limit (`stage-pop<N>.duckdb`; a mismatched rerun is refused). Polite to Hugging
  Face: 3 parts at a time, retries with exponential backoff, the dataset revision pinned.
- **What it writes:** **one SQLite file**, `catalogue-<snapshot>-pop<N>.db`, with chorus's schema
  below, name keys computed by the same rules as `chorus_domain::key`, the indexes built, written as
  `.partial` and renamed only when complete. Its `meta` table records the tier, dataset revision,
  snapshot dates, counts and consistency checks.
- **It never touches chorus.db.** The tier is a parameter (`--min-popularity 1` or `10`).
- **Name keys** are computed in Python by a port of `key.rs`, checked at start-up against
  `crates/chorus-domain/tests/fixtures/name-keys.jsonl` (220 real-world strings: the owner's
  library tags, Spotify names in many scripts, the key's edge cases), which the Rust test
  `name_key_fixture` also checks. A mismatch stops the script, so the two can't drift silently. A
  one-off differential run over 67,953 real names matched too (research/17).
- **Extras** (`--extras`, owner 2026-12-11: "Spotify for metadata and discovery … all in different
  datasets, in the most effective compressed and fast way to access them"): downloaded once for
  ≥ 1 and cut per tier locally (`--extras-tiers 1,10`). Each dataset is written as its own SQLite
  file keyed by the catalogue's rowids, then **merged into the tier's catalogue** (owner: "merge
  everything into the same db") in one transaction, which a crash rolls back; the separate files are
  deleted after the commit (`--separate-extras` keeps them instead). The datasets:
  - `feature`: audio features as exact scaled integers;
  - `track_info` + `track_role`: languages, has-lyrics, original/version title, credited roles;
  - `artist_album`: album edges incl. "appears on";
  - `image*`: cover/artist URLs as 12-byte ids + a head dictionary, rebuilt exactly.

  Their meta rows join the catalogue's, prefixed (`features.count_feature`); `meta.extras` lists
  them. Schemas and sizes in research/17 §4.
- **Compactness from encodings, not a codec** (owner: "the smaller encodings", no filesystem
  compression): see the schema below. Every encoded column keeps a TEXT fallback for values of
  another shape, counted in `meta` (`check_verbatim_*`, expected ≈ 0).

**Imported into chorus:**
- `chorusd catalogue import <file>` (and `POST /api/admin/catalogue`) checks the file's schema
  version and counts, then moves or links it to `<data>/catalogue.db`. There is no row-by-row
  copy: the prepared file *is* the database.
- chorus opens it **read-only** through `chorus-catalogue`.
- **It is not backed up** with user data (rebuildable).
- **Off by default.** With no file, every feature that uses it degrades to provider search and
  says so.

**Schema of catalogue.db** (prepared file, version 2; version 1 stored the ids as text). The full
format reference, decoding rules and the measured search paths for the lookup layer are in
[CATALOGUE.md](CATALOGUE.md):

| Table | Columns (all from the dataset unless noted) | Indexes |
|---|---|---|
| `track` | `rowid` (Spotify rowid), `sp_id`, `isrc`, `name` (from `tracks_ranking`), `name_key` (ours), `duration_ms`, `album`, `disc`, `number`, `popularity` (the ranking's, which defines the tier; 0 for a rescued track), `explicit` | `isrc`, `sp_id` (unique), `album` |
| `album` | `rowid`, `sp_id`, `upc`, `name`, `name_key`, `type` (→ `album_type`), `release_date`, `date_precision` (0 year, 1 month, 2 day), `total_tracks`, `label` (→ `label`), `popularity` | `upc`, `sp_id` (unique), `label` |
| `artist` | `rowid`, `sp_id`, `name`, `name_key`, `popularity`, `followers` | `sp_id` (unique), `name_key` |
| `track_artist` | `track`, `artist`, `position` (0 = main artist; the dataset's row order within a track) | primary key `(track, position)`, `(artist)` |
| `artist_genre` | `artist`, `genre` (→ `genre`) | primary key `(artist, genre)`, `(genre)` |
| `album_type`, `label`, `genre` | `code`, `name`: dictionaries | `name` unique |
| `track_fts` | FTS5 over `name_key` of track (`title`) + main artist (`artist`); contentless, rowid = track, `detail=column`, `columnsize=0`, `unicode61 remove_diacritics 2` | — |
| `feature`, `track_info`, `role`, `track_role`, `artist_album`, `image_head`, `image`, `image_raw`, `image_url` | the merged extras (above; research/17 §4) | their own |
| `meta` | schema version, snapshot dates, tier, counts, checks, the rescue rule, the encodings (`encoding.*`), the extras' meta | — |

The encodings (exact, reversible; `meta.encoding.*` spells them out for the Rust reader of G-173):
- `sp_id`: the 22-character base62 id (alphabet `0-9a-zA-Z`) as a 16-byte big-endian BLOB.
- `isrc`: the upper-cased 12-character ISRC read as a base-36 INTEGER (the dataset mixes cases;
  every ISRC fits 63 bits).
- `upc`: the digits as an INTEGER with a leading 1 (so leading zeros survive: `0094…` → `10094…`).
- `release_date`: INTEGER `YYYYMMDD`, missing month or day as `00`.

**Lookups:**
- By ISRC, Spotify id or UPC: index seeks, well under 1 ms.
- Text: FTS5 gives up to 200 candidates, reranked by chorus-search's text model plus a popularity
  prior. FTS5 is only the candidate step: at 4.5 × 10⁷ rows an in-memory index like the library's
  would cost gigabytes.
- Budget: 30 ms p95 for a text lookup (to be measured in B6; the index is on disk).

**Links:** `catalogue_link` (§3) is filled by a background pass:
- after a scan, ISRC first;
- then text: for recordings without an ISRC, **and for those whose ISRC the catalogue lacks**
  (owner, 2026-12-11: the library holds King Crimson's 1999 remasters, Spotify the 2014 remix;
  Jethro Tull on a compilation). Candidates are the tracks credited to the same artists (name
  key) within 5 s; `chorus_domain::identity::best_match` judges them by the owner's rule of
  decisions_owner.md: equal title cores, same artists, within 2 s merges, **but when both sides
  carry different ISRCs only with a remaster word in a song or album title; otherwise review**.
  On the 25 library songs the ≥ 1 tier misses by ISRC: 5 link (4 King Crimson, Camel's "Echoes"
  via a "Remastered 1989" copy), 2 go to review (Jethro Tull, a re-upload), 18 are not in the
  tier at all (research/17 §5; `crates/chorus-domain/tests/it/catalogue_link_cases.rs`);
- confidence and features stored with every text link;
- exact ISRC links also write `external_id(spotify)`.

<a id="merged-search"></a>
## 9. Merged search and ranking

**As built** [G-169]: the search page asks the library and the services at the same time and shows one
list, the library's rows at once and the services' under them as they come (1.5 s; a slow one is asked
again and fills in).
- **Each thing once** (`chorus-services` `discover/once.rs`): rows of the same song at several services
  make one row that names them all. The same song means the same title without version words, first
  artist and version, and lengths no further apart than a stream may differ (6 s or 2.5 %); a live
  take, another cut and a cover stay rows of their own. Albums and artists by name. A song the
  library has isn't repeated from a service.
- **Order:** what the words name exactly, then rows with every word, then the rest; in each, the
  services' own order. A song's own page beats a video of it. The library comes first, so an owned
  copy wins a tie.
- **Not in the list: songs only the catalogue file knows.** They can't be played until a service has
  them, and then the service's own row is there. The file is used where it adds something: whole
  albums, artists' pages, matching.

**Subsonic** (not built) [G-179]:
- `search3` adds remote hits **only for devices that opted in** (`subsonic_remote_results`,
  default off; owner).
- Remote hits are materialised lazily: their Subsonic ids are hit ids, which `stream` and `star`
  resolve.
- The flag is per device in the device settings (`chorusd device set … --remote-results`,
  `PUT /api/devices/{id}/settings`).

<a id="search-quality"></a>
## 10. Search quality: target and work item

The owner: search quality is very important and must rise **above the 75–80 %** of the ytm
corpus work. The baseline (research/13 §7):
- tracks: 75 % found at all, top-1 55–67 %;
- releases: 58–80 % matched;
- the misses: unfiltered video rows, translated titles, live/medley rows, composer vs performer
  credits, accent variants and look-alike artists, album suffixes, different track splits.

**The target** (Q4; the owner raised top-1 to **above 95 %** on 2026-12-11), measured on the corpus below:

| Metric | Baseline | Target |
|---|---:|---:|
| tracks: top-1 correct (right recording *and* version) | 55–67 % | **> 95 %** |
| tracks: in the first 3 | 70 % | ≥ 97 % |
| releases: matched (top-1 release row whose track list covers the owner's tracks) | 58–80 % | **≥ 90 %** |
| wrong version at top (live/remix where the studio song was wanted, or the reverse) | not measured | ≤ 3 % |
| confident-wrong (a result above the auto-accept threshold that is wrong) | not measured | **0** on the gate's sample |

**The work item** [G-170]: one scorer, `chorus_domain::stream_match` (as built, session 014), used by clustering,
on-play lookup, LB playlist import, the CSV import and captures. Its features, each a named
constant weight (learnable by M5's scorer):
- **title similarity** after `name_key` and stripping of noise words; **version words** parsed
  into `Version` on both sides, compared as a typed agreement (equal / compatible / conflicting),
  never as text similarity;
- **artist similarity** against **all aliases** of the library artist (`artist_alias`, including
  romanised and `credited_as` names) and every credited artist of the hit, so composer vs
  performer and accent variants meet;
- **duration delta** (0 at ≤ 2 s, falling to 0 at 10 s; a hard conflict beyond 30 s unless the
  hit is a different `Version`);
- **album agreement** (`name_key` with edition suffixes stripped: "Remastered", "Expanded…",
  "OST" ≡ "Original Soundtrack", "Deluxe"…);
- **catalogue ISRC evidence:** for a library track with an ISRC, the catalogue gives Spotify's
  canonical title, album, artists and duration. The scorer matches the hit against *those*, and
  takes the best of the two readings (file tags, catalogue);
- **source kind:** a YouTube Music `song` row > an `upload` > a `video`;
- **script and translation:** when the library title and the hit title are in different
  scripts, a match on the other fields (album, duration, track position on the album page)
  carries it. When the release is found, its track list is aligned by position and duration, the
  way the corpus opens releases. That alignment is what fixes translated soundtracks;
- **split releases:** a release whose total duration matches but whose tracks are split
  differently is reported as `split_differently` rather than as missing tracks.

**First measurement (session 014, [research/19 §5](../research/19-stream-speed.md#quality)):**
500 songs drawn from the owner's listening history (private; aggregates only), YouTube Music's
songs page plus the videos page when no song row is sure:
- top-1 **92.2 %**, top-3 92.4 %, **0 confident-wrong**; YouTube Music's own order: 88.4 %;
- on the 462 songs that have a correct row anywhere on the pages: top-1 **99.8 %**;
- 38 songs (7.6 %) have no correct row at all (mostly fan or small-label soundtrack albums, a
  live album, alias-only artist names), counted apart. The remaining gap to 95 % is coverage
  (B2's Bandcamp/SoundCloud, aliases, a second query), not ranking.

**Owner feedback on the misses (2026-12-11; research/19 [§ owner feedback](../research/19-stream-speed.md#owner-feedback)):**
- the length tolerance is proportional: owning max(3 s, 1 %), streaming max(6 s, 2.5 %);
- two typed profiles, `MatchProfile::{Stream, Own}`: streaming is looser, downloads keep the
  strict one;
- one alias evidence book (`stream_match::Aliases`) fed by every source (MusicBrainz aliases and
  band membership, catalogue, library tags, listens, the ListenBrainz mapping), weighed by
  relation, not by source. **YouTube channel names never feed it, not even official channels**
  (owner, session 016): `AliasSource` has no YouTube value;
- a different album is weak evidence only, never a veto;
- re-measured with video-sourced songs labelled: Stream top-1 93.4 %, Own 92.2 %, 0
  confident-wrong in both.

**The owner's three answers (2026-12-11, session 016), as built:**
- **A video-origin song from any uploader** (`SongOrigin::Video` on `Wanted`; the row's
  `ArtistBasis::VideoOrigin`) is taken for **streaming**; for an **own copy only when the user
  explicitly confirms that one match**: `StreamScore::pick` answers `Pick::Confirm(VideoOrigin)`
  under `MatchProfile::Own`, and `OwnPermit::grant` builds a permit from it only together with a
  `UserConfirmation` naming the same stream. A type, not a flag: nothing can download without a
  permit.
- **Length tolerance kept:** stream max(6 s, 2.5 %), own max(3 s, 1 %).
- **No channel-name aliases:** `AliasSource::YouTube` removed (the compiler now refuses one).
- **Between bars** (2026-12-23): "<work> | <title> | OST", "|<artist>| <title>" and "034 - <title> |
  <work> OST" are read part by part. A part that names the album or an artist is not the title, or every
  row of a game would be its title theme; a part that says another version leaves the row unread. A
  soundtrack is named by its work alone, so "(Original Game Soundtrack)" on the album is no hindrance.
- Also: soundtrack-rip wrappers stripped by shape ("<work> OST: 1-11 <title>", "<work> OST - 2-18
  - <title>", "30 <title>", a wanted title's trailing "(<game title>)"), and the MusicBrainz alias
  gathering completed (277 artists, 263 with aliases or relations).
- **Re-measured** (500 songs, labels; [research/19 § session 016](../research/19-stream-speed.md#session-016)):

| Profile | aliases | top-1 | sure and right | confirm first | confident-wrong |
|---|---|---:|---:|---:|---:|
| Stream | none | 93.4 % → **94.4 %** | 93.2 % → 94.4 % | – | 0 |
| Stream | MusicBrainz | 93.6 % → **94.6 %** | 93.4 % → 94.6 % | – | 0 |
| Own | none | 92.2 % → **93.0 %** | 92.2 % → 92.2 % | 4 | 0 |
| Own | MusicBrainz | 92.4 % → **93.2 %** | 92.4 % → 92.4 % | 4 | 0 |

  Still under the > 95 % target: 27 songs (5.4 %) have no right row on YouTube Music's pages at
  all (B2's SoundCloud/Bandcamp rows are not in the captured eval yet; fan arrangements; lengths
  several seconds off). Where a right row exists, top-1 is 100.0 % (stream).

**The check** (owner: live runs by hand, recorded answers replayed in the gate) [G-171]:
- `docs/scripts/search-corpus.sh` (the corpus tool ported from coldstore, calling **chorusd's own
  merged search** over the API, never a copy of its logic).
- It draws a stratified sample of the real library: tracks (300), releases (100), artists (50),
  across tiers (popular, niche, non-Latin script, soundtrack, live, classical). It records every
  provider answer to `tests/fixtures/search-corpus/captures/*.json` with the request, the
  provider, and the extractor versions.
- **Live run:** by hand, when the owner or an agent wants a fresh measurement; it rewrites the
  captures and the report.
- **The gate replays** the captures through the provider adapters (a `Replay` transport behind
  `StreamProvider`) and the scorer. It **fails when a metric drops below the recorded run or
  below the target** (a ratchet, like the debt numbers).
- **The answer key** is the library itself (what we own is the truth). Captures hold song and
  artist names only (fine in public, owner); the library paths stay out of the fixtures.
- Every miss of a live run becomes either a fixed regression fixture or an entry in the report's
  "known misses" list with its category.

<a id="discovery"></a>
## 11. Discovery: sources, the recommender, surfaces

**The shape:** many cheap **candidate generators** → one **personal ranker** → **diversity and
exploration** → surfaces. Every candidate carries its `Why`. Spotify's published architecture
and LB's split into CF and troi follow the same shape (research/13 §2A). chorus can't run CF on
one household, so CF comes from ListenBrainz and the *personal* part is ours.

### Candidate generators (`CandidateSource`, an exhaustive enum)

| Source | What it yields | From | Needs |
|---|---|---|---|
| `LbCollaborative` | recordings LB's ALS model recommends for the user | `/1/cf/recommendation/user/{u}/recording`; it is slow and often fails, so ListenBrainz's own Weekly Exploration playlist stands in when it doesn't answer | the user's LB account |
| `LbPlaylist` | Weekly Exploration / Weekly Jams / Daily Jams entries (§12) | `createdfor` | LB account |
| `LbSimilarUsers` | loves and recent top recordings of the N most similar LB users, minus known ones | `similar-users`, feedback, statistics | LB account |
| `ArtistGraph` | top songs of artists one hop from liked/most-played artists; side projects and members (MB); producers/remixers you like | MB relationships, LB similar artists, YouTube Music related, Last.fm similar (optional), catalogue co-credit and genre overlap | — |
| `ReleaseRadar` | new releases (30 days) of artists the user likes ([as built](#radar)) | LB fresh releases; later MB release-group browse, YouTube Music artist pages | — |
| `Curation` | entries of subscribed feeds: Bandcamp tags and fan collections, Bandcamp Daily, blogs (RSS), radio station plays | `discover_feed` | the user's subscriptions |
| `Radio` | a seed's radio: LB Radio prompt, YouTube Music watch playlist, our graph walk | seed song/artist/tag | — (G-036) |
| `Rediscover` | loved/high-rated songs not played in a long time; albums rated highly, untouched | own listens | — |
| `Completion` | the rest of albums you love 3+ songs of; the discography of artists you own most of | library + catalogue + providers | — |
| `SoundsLike` | nearest neighbours in audio features among owned and cached audio | bliss-rs features (optional) | G-036's analysis |

<a id="radar"></a>
**The radar as built** [G-182] (`chorus-services` `releases.rs`, `chorus-providers` `fresh.rs`): once a
day the server asks ListenBrainz for everything that came out in the last 30 days (one request for
everybody, without an account and without a word about anyone here; `--similar-artists false` turns it
off with the rest). For each person it keeps the albums, EPs and singles of the artists they
[follow](#who-one-likes). Artists they refused never come, nor
compilations, mixes and spoken word, nor what the library has; three of one artist at most, thirty in
all, the artists they like most first. They are the first shelf of the Discover home (`new_releases`) and the
playlist "Release Radar": the first two songs of each (a single's one), looked up like any song from
outside, refilled when a release comes or goes. Deleting the playlist keeps it away; the web's
Playlists page brings it back like any deleted import. Not built: MusicBrainz' and YouTube Music's
own lists (for artists ListenBrainz misses), upcoming releases, following by hand.

<a id="who-one-likes"></a>
**Who one likes** (`chorus-domain` `recommend.rs`, `ArtistTaste`): the plays count, at most three of
one day, and half after half a year. An evening with somebody says more than one song, not ten times more. That
weight orders the new releases and says which artists the suggestions start from.
- **Followed:** loved a song of, starred or rated above three; else heard on two days, with two plays'
  worth left after fading. Somebody dropped three years ago needs some 43 good days with them back then.
- **Known** (never suggested as a discovery) stays at ten plays, however they fell: known isn't liked.
- **Measured** on seven years of one listener, at ten past dates: of the artists played ten times (the rule
  before), 21 % were heard again on three days of the next 180; of the followed, 34 %, from two fifths fewer
  artists and without missing more (95 % of those who came back, before 93 %). Nobody dropped for two
  years came back. Among the first hundred the order matters little (80 % against 78 %).
- That recency with frequency predicts relistening best is also what the ACT-R studies found
  (Reiter-Haas et al., RecSys 2021).

### The personal ranker
A linear score over named features, the same style as SEARCH.md and the weighted shuffle, with
named constants:
- **source prior:** a per-user, per-source multiplier learned from outcomes. A Beta(α, β)
  posterior per `CandidateSource` updated by `played_through` / `liked` (success) versus
  `skipped` early / `dismissed` / `hated` (failure). Sources that work for *you* get more slots;
- **agreement:** the number of independent sources proposing the item (two sources > one);
- **taste affinity:**
  - the item's artist(s) in your loves, ratings and plays (the shuffle's taste snapshot, G-152);
  - genre/tag overlap with your top genres;
  - a penalty for hated artists and shuffle/radio exclusions. Exclusions are a hard "never"
    (the same rule as shuffle);
- **novelty:** known songs are filtered out; songs of artists you know get a lower novelty than
  unknown artists (the Discover view wants new artists, radar wants known ones);
- **freshness:** for radar, release date;
- **popularity:** a weak prior, capped, so an upload with 12 plays doesn't beat a real release of
  the same evidence, and never as a list.

The weights start hand-set and are tuned on the owner's outcomes once there are some.
Logistic regression over the stored outcomes (`discover_item`) is the planned upgrade, with
the same features and no new data needed [G-183].

**Diversity and exploration:**
- **MMR re-ranking:** at most 2 items per artist per 20 and at most 3 per source in a row.
- **A fixed exploration share** (20 % of slots) for candidates from under-sampled sources or with
  low but non-zero scores, so the source priors keep learning.

**Feedback:**
- Every surfaced item writes a `discover_item` row.
- Plays, skips (under 30 s), likes, hates and an explicit "not interested" update its outcome and
  the source's posterior.
- Skips are a *small* signal, as in the shuffle answers: a slight penalty, while playing through
  is a boost.

**Explanations:** `Why` is a small enum with data, rendered by each client:
- `BecauseYouLoved { recording }`;
- `SimilarTo { artist, source }`;
- `MemberOf { artist, band }`;
- `NewFrom { artist, release_date }`;
- `PeopleLikeYou { n_users }`;
- `FromFeed { feed }`;
- `OnLbPlaylist { playlist }`;
- `CompletesAlbum { release, owned_n }`.

### Surfaces
- **Discover home** (TUI key 5, web): shelves with one row per source family:
  - "New from artists you follow";
  - "Because you loved …";
  - "People like you";
  - "From your feeds";
  - "Weekly Exploration" (LB);
  - "Rediscover";
  - "Complete these albums".

  No chart shelf.
- **Generated playlists:**
  - `discover` (weekly, 30 tracks, ranked + diverse);
  - `release_radar` (weekly, from followed artists).

  Both are read-only. "Save a copy" makes a static playlist (session 009's rule for generated
  playlists).
- **Artist page:** "Related" (the graph, with sources) and "New releases".
- **Radio:** from any song, artist, album or tag (G-036's radio, fed by `Radio` + `ArtistGraph`).

<a id="lb-playlists"></a>
## 12. ListenBrainz personalised playlists

**As built** (`chorus-server` `weeklies.rs`, `chorus-services` `playlist_files/made.rs`) [G-180]: for
users who switched on `lb_weeklies` (off by default), with their own ListenBrainz account, every
six hours. Each list comes once, into the folder `ListenBrainz`, as an `external` playlist; its songs are
matched like an import's, and the others are looked up when they are played. Weekly lists leave the
playlist list twelve weeks after they came (`playlist.retired`); their entries stay. Yearly lists stay,
daily ones are not taken. Deleting one keeps it away. Not built: the sync on demand, ISRCs from the
catalogue, the week folders, and feeding the ranker (6).

The design was a port of tuna's F8 (research/13 §3), on the server, per user:
1. **Weekly**, on Monday after LB's generation, and on demand (`POST /api/discover/lb-playlists/sync`):
   `GET /1/user/{u}/playlists/createdfor` with the user's LB token (from their sealed sink
   account; a user without one is skipped with a notice).
2. **For each playlist whose identifier is new:** `GET /1/playlist/{mbid}` (JSPF). The raw JSPF
   is stored as the playlist's hints, and the entries are kept with title, creator, album,
   duration, recording MBID and cover hints (CAA id).
3. **The playlist:**
   - a `playlist` of kind `external`, `source_uri` = the LB playlist URI, named as LB names it;
   - in a playlist folder `ListenBrainz/<year>/W<iso week>` for weekly and daily playlists, and
     `ListenBrainz/<year>` for yearly ones (tuna's layout);
   - a user who deletes one does not get it back (the existing deleted-import rule).
4. **Resolution, per entry:**
   1. a library recording by MBID;
   2. by ISRC via the catalogue;
   3. by text;
   4. otherwise left `unresolved` with its hints, and **looked up on play** (§6).
   - Interactive play never waits for a whole playlist: the first 5 entries are pre-resolved.
5. **Old weeks:** kept as history; a setting (`lb_playlists_keep_weeks`, default 12) prunes older
   weekly ones; yearly ones are never pruned.
6. The entries also feed `LbPlaylist` candidates for the ranker. That is how "Weekly Exploration"
   shows up on Discover home.

Differences from tuna: merged-search matching instead of the first `ytsearch1:` hit, DB entries
instead of files (the playlist-file mirror still writes `.m3u8` when enabled), and freshness by
identifier instead of "a file exists".

<a id="holes"></a>
## 13. Fill holes, listened-not-owned, Spotify CSV, captures

### Fill holes [G-176]
For each owned release:
1. Find its catalogue album: by UPC (barcode tag), else album artist `name_key` + title core +
   track count.
2. Diff the track lists: ISRC first, then disc/position + title + duration.
3. Each missing track becomes a **hole** with a stream found by merged search, a "play" and an
   "own" action, and is listed in `GET /api/discover/holes` grouped by release.

Also: a lossy-only report (releases with no lossless copy) and a transcode-of-lossy suspect
report (both from data we already have). Holes never write anything by themselves.

### Listened but not owned [G-177, G-082]
Built from what was there: every unlinked text is looked for at the stream providers and, when sure,
linked to a song with a page (SCROBBLES.md §Texts not in the library). So the list is one filter,
`GET /api/listens/songs?by=most&owned=false`, shown in the web's Statistics. A row plays like any
song, its stream looked up then; its page has "Download into the library". Texts nobody could place
are on the web's Links page.

### Spotify CSV → playlist [G-174]
**Built (2026-12-22):** a `.csv` of Exportify's in a library folder is imported like any playlist file
(`playlist_files::csv`). A row is matched by ISRC and text at once; one the library lacks keeps its hints and is
looked up like every playlist song (`look_up_entries`), so step 2's exact Spotify id is not used.
- **Input:** Exportify's columns (track URI, name, artists, album, duration, ISRC when present).
- **Match each row, in order:**
  1. the library by ISRC, then by text;
  2. the catalogue by the Spotify track id from the URI (exact), then by ISRC;
  3. merged search, scored by the stream matcher (spotify_to_ytmusic's rule: name_key +
     duration within 3 s, with our version and alias features on top).
- **Output:** a static playlist. Unmatched rows are kept with their hints (`unresolved`), and a
  report lists them.

### Atlas captures [G-185]
`POST /api/captures` (device scope `capture`, which exists in the schema) takes one of:
- a URL, parsed per provider (YouTube, YouTube Music, SoundCloud, Bandcamp, and Spotify: the
  catalogue by track id, with oEmbed for the title when the track is newer than the snapshot);
- or free text `♪ artist – title`, matched by merged search.

The result lands in the generated `captured` playlist. `♪!` also opens a `request` (own it).
"Not found" raises an alert (G-033).

<a id="playlist-files"></a>
## 14. Playlist files: remote entries

The owner's answer: a remote entry in `.m3u8` is the provider URL plus a `remote=` line. The
existing writer (`playlist_files/m3u8.rs`) already writes one `#EXTCHORUS:` line of
`key=value;…` pairs per entry. The remote marker becomes **one more key on that line**, so
readers have one place to look [G-178]:

```text
#EXTINF:264,Radiohead - Karma Police
#EXTALB:OK Computer
#EXTCHORUS:entry=<uuid>;recording=<uuid>;isrc=GBAYE9701368;remote=ytmusic:<video id>
https://music.youtube.com/watch?v=<video id>
```

- **The location line is the provider URL,** so mpv, VLC and other players that understand
  YouTube or SoundCloud URLs play the entry.
- **`remote=<provider>:<ref>`** says the entry is a stream on purpose (not a broken path) and
  which copy it was.
- **When a local copy appears,** the next write switches the location to the relative file path
  and drops `remote=`.
- **XSPF** gets the same in its chorus `<meta>` (`https://chorus.invalid/ns/remote`) and the URL in
  `<location>`; **JSPF** has a `remote` field in its chorus extension.
- **On read:**
  - a `remote=` entry is matched to the copy by `copy_one_per_stream`;
  - a bare provider URL without the key (a playlist written by another tool) is recognised by
    shape (the URL patterns of the four providers), never by a fixed list of sites.

<a id="surfaces"></a>
## 15. API, client-core, TUI, Subsonic, web

**Routes** (OpenAPI-registered; scope `read` unless noted):

| Route | What |
|---|---|
| `GET /api/discover/search` | merged search (SSE, or JSON at the deadline) |
| `POST /api/discover/materialise` | body `{hit}` (a path would land in the logs): the row's track, to queue, like or playlist like any (scope `stream`) |
| `GET /api/library/tracks/{id}/skips` | the parts of a streamed track that aren't music [G-256] (scope `stream`) |
| `GET /api/library/tracks/{id}/look-up` | how an app asks YouTube for this track's stream by itself [G-450] (scope `stream`) |
| `GET /api/discover/home` | Discover shelves with their whys |
| `POST /api/discover/items/{id}/feedback` | `dismissed` / `not_interested` (scope `write`) |
| `GET /api/discover/artists/{id}/related` | the graph, with sources |
| `GET /api/discover/radar` | new releases of followed artists |
| `GET/PUT/DELETE /api/discover/follows` | follows (scope `write` for changes) |
| `GET/POST/DELETE /api/discover/feeds` | curation subscriptions |
| `POST /api/discover/lb-playlists/sync` | sync now |
| `GET /api/discover/holes`, `GET /api/discover/listened-not-owned` | §13 |
| `GET /api/discover/providers` | provider status and extractor health |
| `GET/POST /api/requests`, `DELETE /api/requests/{id}` | own requests |
| `POST /api/imports/spotify-csv` | §13 |
| `POST /api/captures` | scope `capture` |
| `GET/POST /api/admin/catalogue`, `GET/POST /api/admin/extractor` | status, import, hold, update now (admin) |

**client-core:**
- a `discover` module: search streaming, materialise, home, feedback;
- the remote copy plays through the same stream URL path as any copy;
- offline: discover answers come from the server only; the mirror keeps materialised recordings
  like any other.

**TUI** (key 5, today a placeholder):
- shelves;
- a source badge per row (`♪` owned, `YT`, `SC`, `BC`, greyed for catalogue-only);
- the why line;
- `o` to own, `x` for not interested.

**Subsonic:** remote results in `search3` per device (§9); materialised remote songs stream
through `stream` like any song.

**Web:** phase D [G-187].

<a id="plan"></a>
## 16. The plan: B0–B12

Revised from session 012's B0–B11. Each step is done only with server + native API + client-core
+ TUI, Subsonic where it applies, its tests, and the corpus ratchet where it touches search.

| Step | What | Gaps | Done when |
|---|---|---|---|
| **B0** | Survey (research/13) and this design | G-142 | written (this document) |
| **B1** | `chorus-extract` sidecar (protocol, sandbox, supervisor, health), the `StreamProvider` trait, the YouTube Music + YouTube adapters; **updates with canary and rollback** | G-160, G-161, G-162, G-189 | a filtered YouTube Music search answers through chorusd; a planted bad environment is rejected by the canary; a forced bad swap rolls back |
| **B2** | Bandcamp and SoundCloud adapters | G-163, G-164 | both search and resolve through chorusd; a breaker opens on a dead provider without affecting the others |
| **B3** | Signed hits, materialising, remote streaming (G-007's remote half), pre-resolve; remote entries in playlist files | G-165, G-166, G-178, G-007 | play a hit, like it, add it to a playlist next to an owned song; the `.m3u8` has both |
| **B4** | The stream cache: tee, remux, LRU at 25 GB default, pins outside the cap | G-167 | a played hit replays from the cache; eviction respects pins; a scan of a local copy makes the cached one evictable |
| **B5** | Merged search, clustering, ranking rules, catalogue-only greyed, Subsonic opt-in; **the search-quality work item and the corpus** | G-169, G-170, G-171, G-179 | the corpus meets the §10 targets, and the gate replays it |
| **B6** | The catalogue: the preparation script, `chorus-catalogue`, import, `catalogue_link` | G-172, G-173 | the owner's prepared file imports; library ISRC links ≥ 95 % of ISRC-tagged tracks; text lookups within budget |
| **B7** | Spotify CSV → playlist | G-174 | an Exportify CSV becomes a playlist with a report of unmatched rows |
| **B8** | Owning: requests, download into the library, the scanner merge | G-168, G-175, G-035 (queue half) | a pinned stream becomes a tagged file in `Downloads/`, merged into its recording; the request closes |
| **B9** | Fill holes, listened-not-owned | G-176, G-177, G-082 | lists over the real library; play looks the stream up |
| **B10** | ListenBrainz personalised playlists; artist graph; release radar | G-180, G-181, G-182 | Weekly Exploration appears as an external playlist; radar lists a fresh release of a followed artist |
| **B11** | The recommender (generators, ranker, diversity, feedback) and human curation feeds; Discover home | G-183, G-184, G-186 | Discover home shows ≥ 4 sources, each item with a reason; dismissals and skips move the source priors |
| **B12** | Atlas captures | G-185 | a captured URL and a `♪ a – t` line land in "Captured"; `♪!` opens a request |

<a id="b3-as-built"></a>
**B3 as built** (session 017, the `discovery` branch). Its bar is a test
(`chorus-api tests/it/discover.rs::a_hit_plays_is_liked_and_shares_a_playlist_with_an_owned_song`):
search, materialise, play whole and by range, love, playlist beside an owned song, both in the
`.m3u8`, and the bare URL found again after another player rewrote the file.
- **Where:** `services::discover::hits` (signing), `store::remote` (rows), `providers::stream::fetch`
  (bytes), `services::playback::deliver_stream`, `playlist_files` (entries), client-core
  `player` and `library::note`, TUI Discover rows (Enter, `e`, `a`, love).
- **A hit is a track like any other** once materialised, so the queue, likes, playlists, Subsonic
  and scrobbles needed no second kind of song. `Materialised` says when it attached to an owned
  song (which then plays its own file).
- **Kept or hidden:** the first rule (a loved or listed stream joined the library) is replaced by
  §Reachable, owned, hidden [G-363].
- **Fetching:** the server asks for 10 MiB parts (YouTube slows longer ones), waits for
  `available_at`, resolves again on 403/404/410, and continues a cut connection where it stopped.
  It passes the bytes on untouched; HLS is remuxed to `.m4a` by ffmpeg with `-c copy`, and a client
  that asked for another format gets the ordinary transcode, with the URL as its source.
- **Pre-resolve:** the playing and the next two queue entries on every queue edit; the top song of a
  person's search; a hit a person takes. **Never chorus's own look-ups** (playlist songs, listens,
  album pages): until 2026-12-16 each of those resolved one or two streams nobody played, up to 80
  songs an hour, and YouTube answered the server's address with its bot check.
- **An "Artist - Title" video** gives its artist from the title, not from the channel (owner: no
  channel names as artists).
- **Limits, registered:** per-user showing [G-310], cover art for streams [G-311], clearing streams
  nobody kept [G-312]. What only tells of the upload ("(Official Video)") is left out of a kept video's
  title, in any language [G-313].

**B2 as built** (session 014; [REFACTOR-discovery-b2.md](../history/REFACTOR-discovery-b2.md)): SoundCloud
through the sidecar (its search API via yt-dlp's extractor; DRM and 30 s preview tracks dropped;
HLS AAC 160 resolve) and Bandcamp natively (autocomplete search; album pages and MP3 128 resolve
from the page's `data-tralbum`; yt-dlp fallback). Both "done when" checks hold: live search and
resolve through the guarded adapters (`examples/provider_smoke.rs`), and a dead provider's
breaker pauses it while the others answer (a test).

**Speed and search quality** (session 014, between B1 and B2; [REFACTOR-discovery-speed.md](../history/REFACTOR-discovery-speed.md)):
native search, the URL cache, pre-resolve, warm-up; `chorus_domain::stream_match` (the first
part of B5's G-170) measured on 500 of the owner's songs: top-1 92.2 %, 99.8 % where YouTube
Music has the song, 0 confident-wrong.

**B1 as built** (session 013, the `discovery` branch; the full record is
[REFACTOR-discovery-b1.md](../history/REFACTOR-discovery-b1.md)):
- Its three "done when" checks hold.
  - A filtered YouTube Music search answers through chorusd (live and in tests).
  - A planted bad environment is rejected by the canary (`extract_update::a_failed_canary_…`).
  - A forced bad swap rolls back (`extract_update::a_new_set_is_…_rolled_back_when_it_breaks`).
- What differs from the text above:
  - The update state is in the database as designed (`extractor_env`, plus `extractor_hold` and
    `extractor_step`; owner, 2026-12-11; first built as a JSON file).
  - The design's `Version` enum is the library's `RecordingVersion`, which gained `Cover` and
    `Unknown` (owner, 2026-12-11).
  - Extractor alerts (broken, failed canary, rollback, hold) go to every user (owner).
  - The design's `ProviderRef` for streams is `stream::StreamRef`.
  - The canary covers YouTube Music and YouTube only (SoundCloud and Bandcamp come with B2), and
    has no latency-against-baseline check yet.
  - `/api/discover/search` answers JSON at a deadline (default 1.5 s). Late providers fill a
    10-minute cache; the SSE variant comes with B5.
- A finding for B3: YouTube stream URLs answer 403 until the format's `available_at` (a few
  seconds after the resolve). The resolve now carries it, and streaming must wait for it.

Deferred out of phase B:
- the web UI [G-187];
- a YouTube Music account integration [G-188];
- audio-content similarity (`SoundsLike`, with G-036 in M9) [G-036];
- acquiring proper copies (M5, G-035's acquisition half).

<a id="tests"></a>
## 17. Tests

- **Pure domain tests:**
  - the stream matcher on fixtures from the corpus misses (translated titles, live vs studio,
    accent variants, split releases);
  - `Version` parsing;
  - `HitId` sign/verify/expiry (a tampered or expired id is rejected);
  - `Request` transitions (exhaustive);
  - the cache's eviction order and pins as a property test (the cache never exceeds its budget
    outside pins; a pinned entry is never evicted);
  - the ranker's tier rule (importance and ownership never lift a worse text tier, mirroring
    `importance_never_lifts_a_worse_text_match`);
  - diversity caps.
- **Provider adapters:**
  - against recorded answers through a `Replay` transport (the corpus captures, plus a fixture
    per route), so CI never touches the network;
  - the sidecar protocol tested with a fake extractor script that answers typed messages,
    including malformed lines, hangs (timeouts) and crashes (restart).
- **Extractor updates:**
  - a fake PyPI index in a temp dir (a wheel with a bad SHA-256 is rejected);
  - a fake canary that fails (no swap);
  - a swap followed by injected errors (rollback within the watch window);
  - `hold` (no update).
- **Materialise and stream** in chorus-server's e2e:
  - a mock provider serving a small Opus file with ranges and an expiring URL;
  - play → cached copy written atomically;
  - a seek before the tee has the range;
  - URL expiry mid-play;
  - a local file of the same recording scanned → the cached copy becomes evictable and the
    request closes.
- **Catalogue:**
  - the preparation script on a 3-part miniature of the dataset (fixture Parquet, generated)
    gives the expected `catalogue.db`;
  - the name-key fixture shared by Rust and Python;
  - import refuses a wrong schema version.
- **LB playlists:** a mock LB serving `createdfor` and two JSPF playlists → external playlists in
  the right folders, MBID-resolved entries resolved, the rest unresolved with hints; a second
  sync with the same identifiers changes nothing.
- **Search quality:** the corpus replay in the gate (§10), a ratchet that fails on a drop.
- **Real data:**
  - the live corpus run by hand on the owner's library;
  - the catalogue linking measured on the real library (ISRC on 71 % of files, research/08);
  - listened-not-owned over the owner's ListenBrainz history exported into a scratch DB
    (owner, 2026-12-11).
- **The capability matrix** (G-112): every discover route appears in the native API,
  client-core and TUI columns, or as a registered gap.

<a id="failure-modes"></a>
## 18. Failure modes and legal notes

- **YouTube changes its player:**
  - the canary catches it before a swap;
  - live, warnings turn health to `Degraded`, the updater runs at once, and the breaker protects
    search;
  - playback falls back to the cache and to other providers' copies of the same recording.
- **The sidecar hangs or leaks memory:** per-request timeouts, the memory cap, and a supervisor
  restart with backoff. Requests in flight fail as `ProviderError::Unavailable`, never as a
  server error.
- **A bad update:** rolled back automatically within 30 minutes; the version is marked `failed`.
- **A provider removes a video:** the remote copy goes `missing` and the recording keeps its
  other copies. Playing it runs the on-play lookup for a replacement stream, offered (not
  auto-applied) unless the matcher's confidence is above the auto-accept threshold.
- **The catalogue file is absent or stale:** features degrade to provider search, with a notice
  in `/api/discover/providers`.
- **The labs endpoints of ListenBrainz change:** `ArtistGraph` loses one source, and the others
  remain.
- **Privacy:**
  - the LB user name and token are per user, sealed;
  - provider requests carry no user identity;
  - the sidecar sees queries, never users.
- **Terms and law (not legal advice):**
  - streaming from YouTube, SoundCloud and Bandcamp through an extractor is what every
    self-hosted project in research/13 §8 does; it is the user's server and the user's
    responsibility;
  - chorus does not ship any provider credentials;
  - the Spotify dataset is never shipped or redistributed. It is an owner-supplied local file,
    off by default, used as evidence and never identity, and the docs state its legal context
    neutrally (research/13 §6).

<a id="questions"></a>
## 19. Questions for the owner

### Answered (2026-12-11)
- **A1. Purpose:** all four (replace Spotify for unowned songs, find new music, fill holes, play
  captures).
- **A2. Sources:** YouTube/YouTube Music, SoundCloud, Bandcamp; Spotify as metadata only, from the
  Anna's Archive scrape.
- **A3. Remote catalogue queries:** only if viable. Measured not viable (research/13 §6), so:
  import popularity ≥ 1, prepared outside chorus by a one-off script.
- **A4. Cache size:** a config, default 25 GB, pins outside the cap.
- **A5. Owning a song:** downloaded into the normal library, not cached.
- **A6. Subsonic:** remote results opt-in per device.
- **A7. YouTube Music account:** none; maybe later, separate [G-188].
- **A8. Charts:** none. Real discovery instead: taste-based, the artist graph, release radar,
  human curation, plus the survey's additions.
- **A9. yt-dlp/ytmusicapi:** automatic update + test + rollback.
- **A10. Ranking:** catalogue-only greyed; owned first on ties.
- **A11. Listened-not-owned:** the stream is looked up on play.
- **A12. Remote playlist entries:** the provider URL + a `remote=` key on the chorus line.
- **A13. LB personalised playlists:** imported like tuna's F8.
- **A14. Search-quality check:** live runs by hand, recorded answers replayed in the gate; quality
  must beat 75–80 %, as its own work item.

### For you to decide (each with a recommended default)
- **Q1. Does a plain *like* of a streamed song download it into the library, or only an explicit
  pin/"own"?**
  - **Recommended: only an explicit "own" (pin) downloads.** A like counts as taste and keeps the
    song in your library view (session 009) and in the cache (pinned).
  - Your note said "pin/like-to-own", which reads as two triggers. If likes should own too, it is
    a setting `like_owns` (default off), because liking 20 songs from a Weekly Exploration would
    otherwise write 20 lossy files.
- **Q2. Where do owned downloads go?**
  - **Recommended:** a `Downloads/` library directory under the first library root, laid out by
    the renamer's template once it exists (G-134/G-135), `<album artist>/<album> (<year>)/` until
    then.
  - Alternative: straight into the main tree by the template, mixed with your rips (provenance
    still tells them apart).
- **Q3. Which provider wins when the same song is on several?**
  - **Recommended:** YouTube Music (Opus ~135 kbps) > SoundCloud (AAC 160) > Bandcamp (MP3 128)
    > YouTube video.
  - Exception: for an artist whose own Bandcamp page has the release, Bandcamp first, because it
    is the artist's own upload and the path to buying it.
- **Q4. The search-quality target:** top-1 ≥ 90 % tracks, ≥ 90 % releases, 0 confident-wrong,
  ≤ 3 % wrong version (§10)?
  - **Recommended: yes, as the B5 exit criterion.** Then ratchet upward with every fix.
  - An open question for you: which misses hurt most in practice? A wrong version (a live take
    when you wanted the studio one) or "not found"? The scorer can trade one for the other.
- **Q5. The catalogue tier:** popularity ≥ 1 (45.2M tracks, ≈ 11 GB, ≈ 13 GB download) as you
  said, or ≥ 10 (12.4M, ≈ 3 GB)?
  - **Recommended: ≥ 1**, your answer. The measurement changed the numbers (45M, not 56M; 11 GB,
    not 14), not the choice.
  - Where should the one-off script run: the laptop (2 MB/s link, ≈ 2 h), or the homeserver?
- **Q6. Discovery sources that need your accounts:** use your ListenBrainz token (already sealed
  for scrobbling) for LB recommendations, similar users and the personalised playlists?
  - **Recommended: yes, automatically** for any user with an LB sink account; others get the
    sources that need no account.
  - Last.fm similar: only once the installation's Last.fm key exists (G-087).
- **Q7. Human curation feeds:** which do you actually read or listen to?
  - **Recommended start:** Bandcamp tags you name, the fan collections of supporters of albums
    you love, Bandcamp Daily, and 2–3 blogs or radio stations you pick.
  - A reflective question: when you last found an artist you now love, *where* did it come from?
    A friend, a blog, a YouTube rabbit hole, a label, a soundtrack? The answer should decide
    which generator gets the most weight at the start.
- **Q8. How adventurous should Discover be?**
  - **Recommended:** 20 % exploration slots and a novelty preference for unknown artists on
    Discover home; known artists on the radar only.
  - Alternative: a visible "familiar ↔ adventurous" dial (DESIGN-UI innovation 7 explains each
    pick either way).
- **Q9. Keep old Weekly Exploration playlists?**
  - **Recommended:** keep 12 weeks, then prune; yearly ones forever.
  - Alternative: keep all (tuna's behaviour), or only the current week.
- **Q10. Extractor updates on the homeserver:** fully automatic with rollback, as asked, or a
  notice and a one-click "update now"?
  - **Recommended: automatic** (your answer), with the 30-minute watch and an admin hold.
  - What's open is whether a rollback should also **notify you** (default: yes, an alert).

### Answered (2026-12-11, second round)
- **Q1 → a setting.** A plain like does not download by default. Each user gets a `like_owns`
  setting (default off); an explicit "own" (pin) always downloads.
- **Q2 → `Downloads/` first, the template later.** Owned downloads go to a `Downloads/` library
  directory while no renamer template exists. Once one exists (G-193), they are filed by the
  template into the main tree; provenance keeps telling them apart.
- **Q3 → the recommended order, plus your Bandcamp purchases.** YouTube Music > SoundCloud >
  Bandcamp > YouTube video, Bandcamp first on the artist's own page. New: chorus signs in to your
  Bandcamp account and downloads the FLACs of what you bought [G-219].
- **Q4 → a wrong version is worse than "not found".** The matcher is strict: when the version is
  in doubt it offers choices instead of playing a guess. Almost all music is on YouTube, so a
  miss is usually the matcher's fault. The 90 % top-1 target is a floor to ratchet from, not the
  goal. (2026-12-11: the owner raised it to **above 95 %**.)
- **Q5 → run both tiers on the homeserver and compare.** The one-off script runs on the
  homeserver for popularity ≥ 1 and ≥ 10; the measured sizes and hit rates decide [G-172].
- **Q6 → opt-in per user.** Discovery uses a user's ListenBrainz token only when that user turns
  it on; the scrobbling account alone does not imply it.
- **Q7 → friends, YouTube rabbit holes, soundtracks (games, films).** You want to use Bandcamp
  more. So the starting weights favour the YouTube Music related/watch graph and soundtrack
  credits (composer and work links from MusicBrainz), friends' shares come in through captures
  and similar users, and Bandcamp feeds start at a deliberately raised prior.
- **Q8 → a visible "familiar ↔ adventurous" dial**, each pick explaining why it was chosen.
- **Q9 → retire after 12 weeks, keep the data.** Old weekly playlists leave the playlist list
  but are never deleted: their entries stay queryable (for taste and "what did I get that
  week"). Yearly ones stay listed forever.
- **Q10 → automatic rollback and an alert.**
- **Loose ends:** remote entries use `remote=<provider>:<id>` on the existing `#EXTCHORUS:` line
  (G-178 as written). The research sample cache is kept.

<a id="registered-gaps"></a>
## 20. Registered gaps [G-142]

Phase B's work, one row per item. Status and phase are in [GAPS.md](../GAPS.md).

| Id | What |
|---|---|
| G-160 | `chorus-extract` sidecar: JSON-lines protocol with typed requests, the sandbox, the Rust supervisor (timeouts, restart, memory cap), warnings classified as health |
| G-161 | Extractor updates: versioned venvs, PyPI SHA-256 verification, the canary suite, atomic swap, the 30-minute watch with automatic rollback, hold, history (`extractor_env`) |
| G-162 | `StreamProvider` trait, the YouTube Music adapter (filtered search, album, artist with related, watch, explore) and the YouTube adapter |
| G-163 | Bandcamp adapter (HTTP search, resolve through the sidecar) |
| G-164 | SoundCloud adapter (search, HLS resolve, numeric ids) |
| G-165 | Signed hit ids and materialising (match by ISRC/name+duration, attach or create, idempotent) |
| G-166 | Remote streaming: resolve, URL cache, ranged fetch, tee, remux without re-encoding, re-resolve on expiry, pre-resolve |
| G-167 | The stream cache: `stream_cache_bytes` default 25 GB, LRU eviction, pins outside the cap, cached copies evictable when a local copy appears |
| G-168 | Owning a song: download into the library's downloads directory, tagged, merged by the scanner |
| G-169 | Merged search: library + catalogue + providers, deadline streaming, clustering, the ranking rules (owned first on ties, catalogue-only greyed) |
| G-170 | Search-quality work item: the stream matcher with duration, album, `Version`, artist aliases, catalogue ISRC evidence, script-aware release alignment; the §10 targets |
| G-171 | The search-quality corpus: a live run by hand that records answers, and their replay in the gate as a ratchet |
| G-172 | The one-off catalogue preparation script (outside chorus; popularity tier; resumable; the shared name-key fixture) |
| G-173 | `chorus-catalogue`: import of the prepared file, read-only lookups, FTS5 candidates, `catalogue_link` linking pass |
| G-174 | Spotify CSV (Exportify) → playlist |
| G-175 | The `request` table and its lifecycle (origins, states, auto-close, cancel on unlike) |
| G-176 | Fill holes (catalogue album diff), lossy-only and transcode-suspect reports |
| G-177 | Listened-not-owned list with the stream looked up on play |
| G-178 | Remote entries in playlist files: provider URL + `remote=` on the `#EXTCHORUS:` line; read by key and by URL shape |
| G-179 | Subsonic remote results, opt-in per device |
| G-180 | ListenBrainz personalised playlists imported as external playlists (tuna's F8 ported) |
| G-181 | The artist graph: MB relationships, LB similar artists, YouTube Music related, Last.fm similar, catalogue genres/co-credits; `artist_similarity` |
| G-182 | Release radar: follows, LB fresh releases, MB release-group browse, YouTube Music artist pages; the `release_radar` playlist |
| G-183 | The recommender: candidate generators, the personal ranker, source priors from outcomes, diversity and exploration, `discover_item`, the planned logistic-regression ranker |
| G-184 | Human curation feeds: LB similar users, Bandcamp tags and fan collections, Bandcamp Daily, RSS blogs, radio station plays |
| G-185 | Atlas captures (`POST /api/captures`) |
| G-186 | client-core `discover` module and the TUI Discover view (shelves, badges, whys, own / not interested) |
| G-187 | Web: Discover, merged search with sources, holes, requests (phase D) |
| G-188 | A YouTube Music account integration (owner: maybe later, separate) |
| G-189 | Provider and extractor health surfaced to clients (status route, alerts with G-033) |
| G-219 | Bandcamp purchases: sign in to the user's Bandcamp account and download the FLACs of their collection into the library |


<a id="metadata-contract"></a>
## 21. What discovery needs from metadata and gives back

The owner (2026-12-11, session 016): "discovery needs to use metadata as well and vice versa to
enhance each other". The metadata track designs the other side in
[METADATA.md](METADATA.md) on the `metadata` branch (§7 inflows, §8 the two-way contract); this
section is discovery's half, written against it. **Discovery does not build a metadata layer of
its own:** it keeps the providers, the extractor, search fan-out, caching and streaming, and
reads everything it knows about names, versions and lengths through one small port, so the
metadata crate can feed it later without the matcher changing. Nothing moves into a new crate
on this branch: the consolidation ("C-day", METADATA.md §12) moves `stream_match` after both
branches are merged.

### 21.1 What discovery consumes

| What | Why discovery needs it | Port today (`chorus_domain`) | Fed today | Fed later (METADATA.md) |
|---|---|---|---|---|
| **Identities** of the wanted song: title, credit, album, length, ISRC; for a library recording, a listen key or a playlist entry | the matcher's `Wanted` | `stream_match::Wanted` | the caller (eval: the listen sample) | `Wanted` built from consensus values (§8.1) |
| **Aliases**: names of one artist in other scripts and spellings, band ↔ member | alias-only artist misses (romanised names, a member credited as the band) | `stream_match::NameEvidence` (trait); `Aliases` is the in-memory book that implements it | `search-eval-aliases.py`: MusicBrainz aliases and band membership, ListenBrainz mapping names | the brain's `AliasBook` (persistent `artist_alias` + MusicBrainz + catalogue + listen names) behind the same trait. **Never YouTube channel names** (owner, session 016) |
| **Other readings** of the song: the catalogue's title, album, artists and length for its ISRC | a library tag that differs from how the providers spell it (DISCOVERY §10 "catalogue ISRC evidence") | `stream_evidence::MatchKnowledge::readings` | none (empty) | `lookup` with `sources = {catalogue}` (§8.1) |
| **Expected versions and lengths**: the other recordings of the same work, each with its version and length | a live row taken for the studio song; a 2014 remix for the 1999 master | `RecordingVersion` on `Wanted` (parsed from the title today) + `MatchProfile::length_tolerance_ms` | the title's own version words | MusicBrainz works and relations (MD3), catalogue |
| **Song origin**: the song was published as a video first | a video row from any uploader is then a right answer (owner, session 016) | `stream_match::SongOrigin` on `Wanted`; `MatchKnowledge::origin` | the eval's private labels | a recording attribute from listens' `origin_url` (G-257) and the user's confirmations |

### 21.2 What discovery produces

| What | Type (`chorus_domain::stream_evidence`) | Becomes (METADATA.md §8.2) |
|---|---|---|
| **Stream evidence** of a match: provider, stream ref, row kind, title, artists, album, length, availability | `StreamObservation` (built by `StreamObservation::of_match`); `external_ref()` gives the general outside-service id | claims of the stream sources with the `Evidence` policy; an `external_id` for a sure match |
| **How the match was decided**: the pick (`Pick::Take`, `Pick::Confirm(ConfirmWhy)`, `Pick::Ask`), the profile, the score's parts | `StreamObservation::pick`, `profile`, `basis` (`ArtistBasis`) | `match_label` training data (MD7) when a person decides |
| **Found versions and lengths**: a sure row's length; rows of the same song with another version word | `StreamObservation::length_ms`, `version` | a disagreement flag when lengths differ across providers; "a live version exists" hints |
| **Video-origin matches**: a video row accepted because the song is video-origin | `ArtistBasis::VideoOrigin` | a recording attribute (video origin) |
| **Availability**: playable, region-blocked, gone | `Availability` | availability evidence |
| **Labels**: Bandcamp's label and artist page | not carried yet (Bandcamp rows don't parse the label; B2 left) | `release_label` claims (source `bandcamp`) |

The sink is `stream_evidence::EvidenceSink` (one method, `observe`). Today the eval writes an
observation for every top pick (streaming) or every pick an `OwnPermit` can be granted for
(owning) to a private JSONL file (`search_eval --evidence`: 500 and 462 observations on the
sample), the dry run of this contract: it shows what metadata would receive. chorusd has no sink
yet: merged search and the on-play lookup use the matcher in B5, and hand their observations to
the metadata intake once it exists.

### 21.3 Rules of the contract (agreed with METADATA.md §8)
- Stream evidence never creates or merges an identity alone; it confirms one that ids or curated
  sources already made.
- Channel names never become aliases: `AliasSource` has no YouTube value, so the code can't add
  one.
- Discovery never writes metadata tables: it hands observations to the sink.
- An own copy of a video-origin match needs the user's explicit confirmation of that one match:
  `OwnPermit::grant` builds a permit only from `Pick::Take`, or from `Pick::Confirm` together
  with a `UserConfirmation` naming the same stream.

### 21.4 Where the two documents differ (to settle at C-day)
- METADATA.md names the purposes `PickStream` / `PickOwn`; discovery's type is
  `MatchProfile::{Stream, Own}`. Same meaning; the rename happens when the judge moves.
- METADATA.md's `Wanted` carries `isrc` and a typed `version`; discovery's `Wanted` keeps the
  title text and parses the version from it, and gets other readings through
  `MatchKnowledge::readings`. Adding the ISRC is METADATA's MD1 work.
- METADATA.md puts video origin on the recording; discovery has it on the `Wanted` value (an
  attribute of what is asked), filled from wherever the caller knows it.

_Written in session-013 — 2026-12-11 (the phase B design, applying the owner's three rounds of answers)._
