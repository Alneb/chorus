# The owner's web feedback of 2026-12-14, the backend half

The owner's points (verbatim list in the private notes) that live on the server, in the client data
layer or in client-core: views that reload constantly and covers fetched again in every view (2, 10),
albums and artists without pictures (3, and the Discover shelves), streaming matches of the wrong
version (9), thousands of identification questions (7), Connect from the phone (11), and what the live
server's logs showed the same afternoon (every provider paused at once, slow statements on Discover).
The visual parts went to the web UI work in parallel. Open ends are registered in [GAPS](GAPS.md).

## 1. Why everything was fetched again

Three causes, each enough on its own.

1. **A new cover URL in every answer.** Covers and portraits are signed URLs (`/cover/{id}?s=…&exp=…&sig=…`).
   The expiry was `now + 6 h`, so every answer carried a different URL for the same picture, and no
   cache (browser, web view, the apps) could hit. **Now** picture URLs expire at the end of the *next*
   week-long window (`SignedKind::expiry`, chorus-api `library.rs`): every answer within one window
   carries the same URL, valid one to two weeks, and the picture is served
   `private, max-age=<until expiry>, immutable`. Streams keep their exact six hours. Clients round the
   size they ask for to the server's thumbnail edges (`coverEdge` in `web/src/lib/view.ts`, the edges in
   `chorus_domain::picture`, the shared examples in `view-examples.json`), so one picture at one edge
   has one URL everywhere.
2. **Every background change dropped every kept answer.** The web keeps answers until the sync stream
   says the library changed; lyrics, loudness, pictures and links change song after song for hours,
   and each change (at most every 30 s) dropped *everything* and made every open page ask again,
   including the provider-backed ones (an artist's whole discography, a song's streaming versions).
   **Now** (`web/src/lib/staleness.ts`) an update drops only the answers that show one of the changed
   ids (found by shape: any UUID anywhere in the answer), or whose key is the id; listings (newest
   albums, genres, composers) drop on any update since they may gain rows; deletions, resets and copy
   rules still drop everything. A song's streaming versions are a kept answer too.
3. **Found pictures were fetched from the provider on every request.** `/cover/found/{token}` (a
   provider's picture, or since main's f13822cd a release group's Cover Art Archive front) now keeps the
   bytes in the art cache under the picture and edge (`ArtCache::remember`, LRU-trimmed with the other
   entries) and serves `public, max-age=604800, immutable`.

Lyrics were already kept server-side (`lyrics_fetch`: answers stored, "not found" asked again after
`ASK_AGAIN_AFTER_MS`) and per tab in the web; they reloaded through cause 2.

**Measured** (the `browse_then_play_and_cover_through_signed_urls` test): the same album list asked
twice gives the same cover URL, and the picture comes back with `max-age` ≥ one week. Before: a new
URL per answer, `public, max-age=86400` on a URL nobody asked for twice. On a page, before: every cover
of a view fetched again on every visit and on every background change (every 30 s while lyrics or
loudness ran); after: the first visit of the week only.

## 2. Pictures for what the library lacks (items 3 and the Discover shelves)

Main's f13822cd gave MusicBrainz release groups the Cover Art Archive's front through the found-cover
token, with its own copy of the archive's client (a hardcoded URL, a new HTTP client per picture, a
missing front answered 502 and asked again at every page load), and said the catalogue file has no
pictures. A review of it (session 026's commits) found both wrong. Now `Picture` names a record and
never fetches by itself: `CoverArt { mbid: Mbid<ReleaseGroup> }` (the same JSON as before, so tokens
already handed out still open), `Catalogue { kind, id }` and `Record { record }`, all fetched through
the wired picture sources. A missing picture is 404 and remembered. What else:

* **Artists the library doesn't have** (Discover's "Artists for you", related artists, an artist page
  from MusicBrainz) carry `picture_url`: the library's portrait when the artist is here, else
  `/cover/found/{token}` naming the record (`Picture::of_record`).
* A record's picture is served by `Metadata::outside_picture`: the wired picture sources in order
  (Cover Art Archive, fanart.tv, Wikidata, the catalogue file), then what the record names (a
  MusicBrainz artist's Wikidata item and Spotify page), fetched once, kept in the art cache, thumbnailed
  like any cover. "None" is remembered in `lookup_cache` under the background pass's own keys, so a page
  shown again asks nobody.
* **The catalogue file's pictures** (owner, 2026-12-14). The file format has `image_head`, `image`,
  `image_raw`, `image_url` (CATALOGUE.md §4) when `catalogue-prepare.py` ran with the extras (merged into
  the catalogue file by default). Nothing read them. `CataloguePictures` (chorus-metadata-sources) is a
  picture source for catalogue albums and artists: it rebuilds the URLs (`https://i.scdn.co/image/` ‖
  head ‖ hex(id), the raw hashes, the verbatim rows), widest first, and fetches one. Only the picture's
  address goes out. It is wired last, so it answers for catalogue records, and for owned albums only
  after the archive had nothing (the background pass asks the album of one of the release's
  catalogue-linked songs). `Catalogue::open` logs `images=true|false`: **whether the deployed file has
  the tables shows in that line**. The prepare script writes them (`write_images`) and merges them by
  default; f13822cd's "the catalogue file has no pictures" was wrong. A verbatim `image_url` row could
  name any host: only `https://i.scdn.co/` is fetched.
* **The provider is the fallback.** The day's albums to try used one provider album search per
  catalogue album. Now the record's picture is fetched first, in the background (`Whole::pictured`,
  which also warms the cache for the page), and the provider is asked only when no source has one.
* Popularity is not used for any of this (owner: "dont use popularity").
* **What the robustness review found in the cover path** (`review-covers-connect-extractor-offline-2026-12-14.md` §1):
  - Sidecar pictures are found in any letter case (`Folder.JPG`) and one folder up when the file's
    folder is a disc's (`Album/CD1/…` looks at `Album/cover.jpg`, never at the library root).
  - Provider pictures share one reqwest client (`stream/cover.rs`: its pool and resolved names are
    kept instead of a DNS lookup per picture). A provider answer 404 or 410 is permanent, and a
    permanent miss is remembered for 24 h in `ArtCache` (`miss`/`missed`), so a page shown again
    asks nobody.
  - The API's "no picture" answer (`no_picture`: `/cover`, `/cover/found`, `/artist-image`) is 404
    with `Cache-Control: private, max-age=3600`; the desktop app's media scheme adds its day-long
    cache only to 2xx answers, so a transient 502 is no longer kept as a placeholder for 24 h.
  - Still open: the server doesn't know "no art" before a DTO is built (an unconditional
    `cover_url`/`picture_url` costs a cached 404), the art URL still mixes picture, signature and
    size, the app's media scheme doesn't read `client-core`'s cover cache offline, and the per-request
    signer lookup and sidecar stats have no memo: G-406, G-407.

## 3. The extractor and the breakers (live server, 2026-12-14 15:37–15:43)

The logs: under load (load average 14), two searches ran past their 5 s deadline, the supervisor judged
the shared extractor hung and killed it, every request in flight failed as "the extractor restarted",
and each provider's breaker counted that, so YouTube Music, YouTube and SoundCloud all paused for five
minutes, twice in six minutes.

* **A queue in front of the sidecar.** At most as many requests are sent as it has workers
  (`Launch::workers`, 4); the others wait here, and a request's deadline starts when it is sent. Before,
  a dozen searches went in at once and the last ones ran out of time inside the sidecar's own pool.
* **A hang is a process that stops answering.** Two timeouts in a row send a ping (a `version` request,
  no network); the process is killed only when the ping goes unanswered too.
* **The extractor's trouble is no provider's failure.** A restart in flight and the backoff after it are
  `ExtractError::Busy` → `StreamError::Busy`, which no breaker counts (`trips_breaker`). The supervisor
  has its own backoff. Breakers still open on what says something about one provider (unavailable,
  timeout, breakage), and still recover by themselves (half-open after five minutes).
* **No burst from the background.** The day's albums to try read 40 artists; when MusicBrainz was slow,
  each artist of ours fell back to provider searches. `Whole::artist_patiently` waits for the metadata
  sources and never searches the providers. Background pre-resolves are shed when the extractor is
  busy (`Extractor::idle`: fewer than two workers free), so a guess at the next song never takes the
  worker a person's search waits for.
* **One death is booked once.** Every request in flight when the process dies fails as `Crashed`, but
  the first to see it books the restart, the health failure and one backoff step (`Live::book_end`);
  before, six in-flight requests counted six restarts and pushed the next start to the 60 s cap. The
  hang restart books its process the same way.
* **Workers warm before the handshake** (`extract/…/__main__.py` `warm()`, `handlers.warm()`): after
  a restart all four threads built their `YoutubeDL`/`YTMusic` on the first request; on a loaded
  machine cold requests ran past their deadlines and looked like a hang, restarting it again. The
  warm-up holds the handshake at most 10 s (chorusd waits 15 s).
* **The ping is answered while the workers are busy.** `version` is handled on the sidecar's stdin
  reader thread (the liveness lane), not queued behind four slow searches, so a ping tells a hung
  process from a loaded one.
* **A half-open probe is given back when its caller goes.** `ProbeTicket` in `stream/guard.rs` drops
  before its outcome is booked (the caller's future was dropped, or the rate limit sent it back) and
  releases the probe (`Breaker::abandon_probe`), so the next call probes instead of the breaker
  refusing every call forever.
* Still open (G-408): the sidecar has no cancel, so a request past its deadline keeps a worker until
  the provider answers; `log_stderr` stops at the first non-UTF-8 byte, `MAX_LINE` is checked after
  the whole line is buffered, an `Out.send` failure in the error branch leaves its request unanswered,
  and `YTMusic()`'s session timeout is unverified.

Tests: `extract_sidecar.rs` (slow requests alone never restart a process that answers a ping; a process
that answers nothing is restarted and requests meanwhile are `Busy`; a broken provider still opens only
its own breaker; `a_crash_with_requests_in_flight_is_one_restart`), `stream/guard.rs`
(`an_abandoned_probe_lets_the_next_call_probe`), `art/tests.rs`
(`sidecars_any_case_and_a_discs_album_folder`), and the sidecar's Python
`test_a_version_is_answered_while_the_workers_are_busy`.

## 4. Queries

`EXPLAIN QUERY PLAN` on a database built from the migrations:

* `artist_edges` (Discover home): SQLite walked every artist record of three sources and scanned the
  asked list for each (`SEARCH r USING COVERING INDEX (source=? AND kind=?)`, then `SCAN j`). With
  `CROSS JOIN` the asked ids stay outermost: `SCAN j`, `SEARCH r (source=? AND kind=? AND
  external_id=?)`. 200k records, 40 ids: 3.1 ms → 0.23 ms.
* `artists_heard` (Discover home): four joins ran once per listen. The listens are now counted per song
  and period first, and the joins run once per (song, period). Same plan shape, rows into the joins
  divided by the plays per song per period.
* The catalogue link sweep's slow statement (`SELECT typeof(t.sp_id) || ':' …`) is the shared head of
  every catalogue lookup; the log line doesn't say which tail. Without the file here it can't be planned:
  G-384.

## 5. Streaming versions (item 9)

The owner's case: "The Court of the Crimson King" from *Radical Action to Unseat the Hold of Monkey
Mind* (live, 6:57); most rows offered were the 1969 studio take (7:14, 10:03) or covers. The cause: a
provider's song rows carry the label's bare title, so a track of a live album read as `Original`,
conflicted with the wanted `Live` exactly like the studio take, and the studio take won on album and
plays. Now:

* a row whose album is a live album is live (`offer_version`, the same rule that already made the
  *wanted* song live from its album);
* a song's versions list (`rank_versions`, used by `Discover::versions`) orders by version fit (the
  wanted version, then rows that don't say, then others), covers last, then the closest length.

Prior art: Picard and beets weigh duration and album in a distance, but neither knows live from studio
beyond the release's secondary type; MusicBrainz's "live" release-group type is the same signal read
here from the album title. Test: `a_live_albums_song_lists_its_live_takes_first_and_covers_last`
(the order 6:57 live, the live video, 7:14, 10:03, the cover).

## 6. Open ends

| Gap | What |
|---|---|
| G-380 | Connect on the phone: no device picker in the phone layout (the web UI's part) |
| G-381 | Streaming versions: the order is fixed, a "different version" label is not |
| G-382 | The identification questions: counted by `docs/scripts/review-classes.sql` on the live copy first |
| G-383 | Connect liveness: done both ways; a transfer still isn't acknowledged |
| G-384 | The catalogue sweep's slow statement needs the real file |
| G-385 | The catalogue's lookups still order by popularity |
| G-386 | Discover's provider lines (the web UI's part) |
| G-387 | Recommendations from audio features, later |
| G-388 | A MusicBrainz artist page's first view fills its pictures in over seconds |
| G-406 | Covers: DTOs still always send `cover_url`/`picture_url` (no `has_art`), so a coverless item costs a 404 (cached an hour); an owned album's cover never falls back to a provider/archive picture at request time (the metadata pass fills release pictures from the picture sources); the content-addressed `ArtRef` restructuring is not built |
| G-407 | Covers: the desktop app's media scheme still proxies to the server rather than reading `client-core`'s cover cache (no covers offline in the app); `/cover` re-checks the signer in the DB and stats sidecars per request with no memo; an embedded picture changed since the scan is looked up under the scan's old hash until a rescan |
| G-408 | Extractor: the sidecar has no cancel for a request past its deadline (its worker stays busy until the provider answers); `log_stderr` stops at the first non-UTF-8 byte, `MAX_LINE` is checked after the whole line is buffered, `Out.send` failing in the error branch leaves a request unanswered, and `YTMusic()`'s session timeout is unverified |

_Updated in session-020 — 2026-12-14 (written)._
_Updated in session-020 — 2026-12-14 (the robustness review's covers and extractor points; G-406–G-408)._
