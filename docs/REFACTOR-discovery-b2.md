# Discovery B2: SoundCloud and Bandcamp (as built)

Session 014, the `discovery` branch. DISCOVERY.md §16 step B2 (G-163, G-164): both providers
search and resolve through chorusd, each behind its own breaker and bucket, and a dead one never
stops the others.

## 1. What was built

| Piece | Where | What it does |
|---|---|---|
| SoundCloud adapter | `chorus-providers/src/stream/soundcloud.rs` | Sidecar-backed. Search: SoundCloud's own search API (`api-v2 …/search/tracks`) through yt-dlp's SoundCloud extractor, which keeps the client id current. Resolve: yt-dlp (`resolve_item`), AAC 160 over HLS. Rows are `upload`s keyed by the numeric track id. No album or artist pages yet. |
| Bandcamp adapter | `chorus-providers/src/stream/bandcamp.rs` | Native Rust. Search: the site's autocomplete API (one POST; tracks, albums, artists at once). Album pages and resolve: the page's embedded `data-tralbum` JSON (tracks, durations, links, the MP3 128 URL and its `token=<unix s>` expiry). A page it can't read is resolved by the sidecar's yt-dlp instead. No artist pages yet. |
| Sidecar protocol | `extract/src/chorus_extract/protocol.py`, `extract/protocol.rs` | Providers `soundcloud`, `bandcamp`; search scope `tracks` (SoundCloud's only one); a new kind `resolve_item {provider, item}` for SoundCloud ids and Bandcamp track pages, shape-checked on both sides (`ResolveItem::of` only builds from a validated `StreamRef`). |
| SoundCloud rows | `extract/src/chorus_extract/items.py` (`soundcloud_track`, `soundcloud_playable`) | The label's credit (`publisher_metadata.artist`, `album_title`) over the uploader; `full_duration`; the 500 px artwork; plays. **Unplayable tracks are dropped**: `policy` BLOCK or SNIP (30 s Go+ previews), or only DRM / snipped transcodings (major-label tracks; yt-dlp refuses them: "DRM protected"). |
| Domain refs | `chorus-domain/src/stream.rs` | `AlbumRef::Bandcamp(BandcampItemUrl)` (album pages only), `ArtistRef::Bandcamp(BandcampBandUrl)` (`https://<host>`), `BandcampItemUrl::{parse_track, parse_album, kind, root}`; a Bandcamp `StreamRef` is a track page only. |
| Server | `chorus-server/src/discover.rs` | The providers in the owner's order: YouTube Music, SoundCloud, Bandcamp, YouTube, each `Guarded` (breaker; 2 req/s for the new ones). |
| Canary | `extract/update/canary.rs` | A `soundcloud search` probe (at least one playable row), because the sidecar reaches SoundCloud through yt-dlp internals an update may change. `canary.json` may override the query (`soundcloud_query`). |
| Live check | `chorus-providers/examples/provider_smoke.rs` | One search and one resolve per provider, built exactly as chorusd builds them. |

Client side: nothing new was needed. The wire already has the `SC` and `BC` badges and the
`upload` kind; client-core's rows and the TUI's discover view draw whatever providers answer;
the providers line ("YouTube Music 20 · SoundCloud 5 · Bandcamp paused") comes from the server.
Subsonic doesn't show provider rows (B5 makes that opt-in).

## 2. Measured (live, 2026-12-11, `provider_smoke`, warm)

| Provider | Search | Resolve | Format | URL valid for |
|---|---:|---:|---|---:|
| YouTube Music | 597–679 ms (3 pages) | 3.1–3.4 s | Opus/webm | 6 h |
| SoundCloud | 441–1024 ms (first call fetches the client id) | 0.7–1.2 s | AAC 160 (m4a over HLS) | not stated (the cache keeps it 30 min) |
| Bandcamp | 363–379 ms | 1.1 s (native page read) | MP3 128 | 24 h |
| YouTube | 1.0–1.2 s | 2.3–2.5 s | Opus/webm | 6 h |

In-process SoundCloud search warm: 194–352 ms (research/13 measured 6.3 s from the CLI).

## 3. Decisions and why

- **SoundCloud search through yt-dlp, not native.** Its API needs a `client_id` scraped from
  soundcloud.com's scripts, which changes; yt-dlp owns that and the updater keeps yt-dlp
  current. The cost is one call into a yt-dlp internal (`_call_api`), documented in the handler
  and watched by the canary. yt-dlp's own `scsearch` was not used because its flat rows don't
  say whether a track is playable, and most label tracks aren't (DRM); a row that can't play is
  worse than no row.
- **Bandcamp native.** Its search API and its pages are plain HTTP with stable, documented-by-use
  shapes, and one GET of a track page gives the stream: no Python on the path. yt-dlp stays the
  fallback for a page this code doesn't understand.
- **SoundCloud and Bandcamp rows are `upload`s**, the artist's own; YouTube Music `song` rows
  still rank first (DISCOVERY.md §9). Bandcamp search rows carry no duration (the autocomplete
  doesn't say); the album page and the resolve do.

## 4. Failure modes

- SoundCloud changes its API or client-id scheme: the `extractor` error class trips the breaker,
  the canary fails the next update until yt-dlp follows. Search answers "SoundCloud failed"; the
  other providers are unaffected (test
  `a_dead_provider_is_paused_by_its_breaker_and_the_others_keep_answering`).
- Bandcamp changes its page: `Shape` → yt-dlp resolves; album pages fail as `Broken` (breaker).
- A Bandcamp track with no stream (pre-order, sold only): `NotFound`, not a breaker failure.
- SoundCloud's HLS stream needs a remux to play as a file: B3's player handles HLS (§6).

## 5. Tests

- Rust: `stream::bandcamp` (search rows → tracks/albums/artists with bad rows dropped; an album
  page's streaming tracks with entities decoded and per-track artists; a track page's MP3 and
  expiry; an album page refused as a stream; HTML entities), `stream::tests`
  (`bandcamp_pages_are_told_apart`), `extract::protocol::item_resolves_carry_the_validated_key`,
  the breaker-isolation test above. Fixtures in `tests/data/bandcamp/` are synthetic (invented
  names), built in the real pages' shape.
- Python: `test_typed_requests` (SoundCloud search, `resolve_item` for both),
  `test_rejects_urls_and_unknowns` (wrong scopes, wrong kinds, a URL or `0` as a SoundCloud id,
  an album or `file://` as a Bandcamp track), `test_soundcloud_rows_keep_label_credits_and_drop_unplayable`.

## 6. Left (G-163, G-164)

- SoundCloud playlists (as albums) and user pages; Bandcamp artist pages (`/music`).
- Bandcamp rows have no duration until opened: B5's matcher may open the top few.

_Written in session-014 — 2026-12-11._
