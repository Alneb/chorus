# Scrobble sinks and history imports (M2, `chorus-providers`)

_Session 004 (2026-12-08), built in a worktree alongside the M2 core (domain types, store, ingress, outbox: [SCROBBLES.md](SCROBBLES.md)). This crate holds only the edges: HTTP clients for ListenBrainz and Last.fm, and pure parsers for exported histories. No store, no outbox, no scheduling._

## What is here
| Module | What it does |
|---|---|
| `http` | The shared client: `User-Agent: chorus/<version>` (nothing personal), no redirects, 10 s connect / 30 s request timeouts; `ProviderError { class: RetryClass, message }` (implements `Classify`); `Retry-After` (seconds or HTTP date); bounded answers (`read_body`, `Answer`, below) |
| `scrobble` | The port: `ScrobbleSink { sink(), submit(&[SinkListen]) -> Vec<Outcome>, now_playing, set_love }` |
| `listenbrainz` | `ListenBrainz`: submit (`single` / `import`), `playing_now`, `delete_listen`, `find_msid` (reads `/1/user/{u}/listens` back to learn a listen's MSID for a delete), recording feedback, `validate_token`; rate-limit headers |
| `lastfm` | `LastFm`: `track.scrobble` (50 per request), `track.updateNowPlaying`, `track.love`/`unlove`, web auth (`auth.getToken` → approve → `auth.getSession`), `user.getRecentTracks` pages; `sign` |
| `import` | `ExternalListen` + `ImportReport`; parsers `listenbrainz`, `lastfm`, `maloja`, `spotify`; `json_stream` (streaming JSON) |

## Prior art (surveyed before building, the owner's rule)
| What | Licence | Taken | Avoided, and why |
|---|---|---|---|
| **`listenbrainz` crate** (InputUsername/listenbrainz-rs, 0.8.1, Dec 2024; repo active Nov 2026) | MIT | The endpoint list as a checklist | As a dependency: it is **blocking** (attohttpc, a second HTTP stack next to our reqwest), its errors are `Api{code, error}` with no rate-limit headers or `Retry-After`, and it has no recording-feedback call. We'd wrap and re-classify everything anyway; the client is ~300 lines |
| **`rustfm-scrobble`** (1.1.1, Jan 2021; repo untouched since 2022) | MIT | Confirmation that `format=json` stays out of the signature (it puts it in the URL, unsigned) | Unmaintained, errors are strings, blocking |
| **pylast** (Python, maintained) | Apache-2.0 | Cross-check of the lfm error-code table and its retry set (8, 11, 16, 29 and 5xx are retryable) | — |
| **Koito** importers (`internal/importer/*.go`, read 2026-12-08) | MIT | The input shapes it accepts (LB zip `listens/*.jsonl`, Last.fm array of `{"track": [...]}` pages, Maloja `scrobbles`, Spotify rows), its Spotify field names, its Maloja `" • "` observation (documented, left to the core) | Its **whole-file decodes** (`json.NewDecoder(...).Decode(&export)`): we stream. Its LB `listened_at` as `int64`: the current export writes floats, so every row would fail to decode and be dropped. Its Spotify rule `reason_end == "trackdone"` only: it drops every song ended with "next" after minutes of listening. Its Last.fm rule "album blank → use the track name" (invents data). No code ported: the Go is mostly glue to its catalog; what mattered were the formats, now verified at the source |
| **listenbrainz-server** `background/export.py` (the export writer) | GPL-2.0-or-later | The exact zip layout and line format | — (format only, no code) |
| **Maloja** `proccontrol/tasks/export.py`, `database/sqldb.py` | GPL-3.0 | The export's exact keys (`scrobbles[].time/track{artists,title,album{albumtitle,artists},length}/duration/origin`) | — (format only) |
| **tuna** (the owner's TUI being retired) | ours | The lesson already in `chorus_domain::retry`: a transient error must never be stored as a final answer | Its LB-sync mistakes (research/00) |
| **wiremock** (mock HTTP server crate) | MIT/Apache | — | Not added: a 100-line axum mock (`tests/mock/`) records requests and scripts answers, and axum is already a dependency |

**Decision: thin reqwest clients of our own** behind the `ScrobbleSink` trait. Reasons: one HTTP stack (reqwest, as `openidconnect` and `chorus-client-core` use), errors classified at the source with rate-limit data, and no maintained async crate covering both services.

## Design
### The port
```rust
pub trait ScrobbleSink: Send + Sync {
    fn sink(&self) -> Sink;                                   // chorus_domain::outbox::Sink
    async fn submit(&self, listens: &[SinkListen]) -> Vec<Outcome>;   // one Outcome per listen, in order
    async fn now_playing(&self, text: &ListenText) -> Result<(), ProviderError>;
    async fn set_love(&self, text: &ListenText, loved: bool) -> Result<(), ProviderError>;
}
pub struct SinkListen { pub at: UnixMs, pub text: ListenText }       // start time + the text as submitted
```
- `Outcome` and `Sink` are the M2 core's (`chorus_domain::outbox`), so the worker feeds each result straight into `Delivery::after`. A sink **never retries or gives up by itself**: it only classifies. A request-wide failure (network, 401, 429) becomes that outcome for each listen it carried.
- `ListenText` is the core's validated text; MBIDs, ISRC, track number, duration and the client name travel with it.

### How the core calls it (for the outbox worker in chorus-services)
The core (main, commit fa5ef4d) defines its own port, `chorus_services::scrobble::outbox::ScrobbleSink`: `submit(user, &[OutgoingListen]) -> Vec<Outcome>` and `now_playing(user, &ListenText) -> Result<(), RetryClass>`, one sink object **per service serving every user** (since session 009: per protocol serving every account, `submit(account, …)`; [REFACTOR-scrobble-accounts.md](../history/REFACTOR-scrobble-accounts.md)). The clients here are **per account** (one token / session key each). They compose without changes on either side: a small adapter in `chorus-server` (the wiring crate, which may depend on both) implements the core's trait by looking up the user's client and forwarding: `OutgoingListen { at, text, .. }` → `SinkListen { at, text }`, `ProviderError` → its `class`; a user without credentials gets `Refused { class: Auth }`. **Built (session 004, M2 wiring):** `chorus-server/src/sinks.rs` (`AccountSink`), with the credentials sealed in the database (`sink_account`, migration 0003); scheduling, the `chorusd sink` and `chorusd import` commands and the end-to-end test are described in [SCROBBLES.md §"Sink accounts and forwarding"](SCROBBLES.md#sink-accounts-and-forwarding). The steps below are what it does.
1. Load the user's sink settings (LB token, Last.fm session key) from secrets; build `ListenBrainz::new(base, token)` / `LastFm::new(base, auth_url, account, Some(sk))` once per user and keep it (the LB client remembers its rate-limit window).
2. Pick due deliveries for one sink, at most `Sink::max_batch()` (1,000 / 50), oldest first; call `submit`; for each listen apply `Delivery::after(outcome, now)`.
3. Now-playing: call once when a play starts; ignore failures except logging (Last.fm says not to retry them).
4. Loves: on a like, call `set_love`; for LB without a recording MBID it answers `Permanent` (see open questions).
5. Run imports on a blocking thread (done in `chorus-server/src/import.rs`): `spawn_blocking(move || parse(..., &mut |l| tx.blocking_send(l)))` with a bounded channel; the async side dedups and stores in batches, and shows the `ImportReport`.

### Bounded answers (`http::read_body`, session 004, night hardening)
Every client reads its answers through one function, so no configured host (a wrong base URL, a captive portal, a hostile mirror) can make chorus hold an unbounded body. The 30 s request timeout alone is no bound: on a LAN it is gigabytes.

| Call kind (`http::Answer`) | Used by | 2xx limit | Over the limit is | Why that class |
|---|---|---:|---|---|
| `Ack` | every write: LB submit, feedback, delete, playing-now; Last.fm POSTs (scrobble, now playing, love) | 1 MiB | `Transient` | the service may have taken the request; sending it again is harmless (identical scrobbles are one), while `Permanent` would fail listens that were perhaps accepted. The outbox backs off and never gives up |
| `Page` | LB `validate-token`, LB listens page (`find_msid`), Last.fm GETs (`getRecentTracks`, `auth.getToken`/`getSession`) | 4 MiB | `Permanent` | the same question gets the same answer; the largest real page (Last.fm, 200 extended tracks) is ~0.5 MiB |
| `Catalogue` | MusicBrainz search, recording and ISRC lookups | 16 MiB | `Permanent` | a lookup lists every release of a recording (a standard on thousands of compilations is megabytes); the MusicBrainz step caches a permanent failure as a miss and asks again after the miss backoff, instead of stalling every sweep on one text |

- **Error bodies** (any non-2xx) are read only up to 64 KiB (`ERROR_BODY_LIMIT`), then dropped unread: the class comes from the status (and Last.fm's `error` code, which is in the first bytes), never from the size.
- **How:** a `Content-Length` over the limit fails before reading; otherwise the body is read chunk by chunk and abandoned one chunk past the limit (the connection is dropped, so the server stops sending). At most the limit plus one network chunk is ever held.
- **Long sorted lists are cut, not refused** (`http::read_first_items`, session 021): LB's `popularity/top-recordings-for-artist` takes no count (`count`/`limit` are ignored, and the docs list none) and answers every recording of the artist, sorted by listens: 4,902,174 bytes and 7,108 rows for a big artist (measured 2026-12-14), over the `Page` limit, so the artist's best-known songs were refused. Only the first few elements are wanted, so the reader scans the JSON array as it arrives (brackets and braces outside strings; a comma at depth 1 ends an element), keeps the first *n*, closes the array and drops the connection. A `Content-Length` over the limit is no refusal there; the kept part still has to fit the limit (one element over 4 MiB is the same `Permanent` as before). A body that is not an array (a block page) is read and reported as usual. No library: serde_json cannot stop inside an array, and the streaming readers (struson) are synchronous; the scanner is 50 lines with unit tests over every chunk size.
- **Tests** (`tests/bounded_answers.rs`): bodies one byte over each limit, generated in the test, for each kind and class; an answer exactly at the limit is read; a 64 MiB 502 and 401 are cut and classified by status; a server with no `Content-Length` streaming 64 MiB sees the client hang up after a few MiB.

### ListenBrainz (`listenbrainz.rs`)
- Facts checked on 2026-12-08 against the [core API](https://listenbrainz.readthedocs.io/en/latest/users/api/core.html), [JSON](https://listenbrainz.readthedocs.io/en/latest/users/json.html), [feedback JSON](https://listenbrainz.readthedocs.io/en/latest/users/feedback-json.html) and [rate-limit](https://listenbrainz.readthedocs.io/en/latest/users/api/index.html) pages: `MAX_LISTENS_PER_REQUEST = 1000`, `MAX_LISTEN_SIZE = 10240` bytes, `MAX_LISTEN_PAYLOAD_SIZE = 10240000`, `LISTEN_MINIMUM_TS = 1033430400`; `single` and `playing_now` hold exactly one listen, `playing_now` without `listened_at`; `Authorization: Token <token>`; 200 / 400 (bad JSON) / 401 (bad token); feedback `score` 1 = love, −1 = hate, 0 = remove, by `recording_mbid` or `recording_msid`; `delete-listen` takes `listened_at` + `recording_msid` and LB deletes at the next hour; `validate-token` answers 200 with `valid: true|false`.
- **Request kind:** one listen → `single`; more → `import` batches of ≤ 1,000 listens and ≤ the payload size.
- **Local refusals (no request):** `listened_at` before 2002-10-01, or a listen over 10,240 bytes serialised (each text field is within chorus's 1,000-character limit, but 4-byte characters add up). Both `Permanent`.
- **Bisecting:** LB answers 400 for the whole request when one listen is bad. A failed multi-listen request with a *permanent* class is halved until the bad listens are alone, so one malformed listen can't fail 999 good ones. Cost: about 2·log2(n) extra requests per bad listen; good listens are sent exactly once (tested).
- **Rate limits:** every response's `X-RateLimit-Remaining` / `X-RateLimit-Reset-In` (seconds; LB recommends it over `X-RateLimit-Reset` because it survives a wrong clock). When the window is used up, or on a 429, the client **refuses further calls locally** until the reset (`RateLimited { until }`, no request sent). A 429 without headers waits `Retry-After`, else 60 s.
- **A 2xx that is not LB's JSON** (LB answers a client it blocks with a web page and status 200, 2026-12-13) is `Transient`, and its error now says what came: the status, the content type, the size and the first 60 characters (`ListenBrainz answered 200 but not with its JSON (text/html; charset=utf-8, 5120 bytes: '<!DOCTYPE html>…'); blocked or down?`). An empty 2xx data answer means what a 204 means (nothing yet), as LB documents for recommendations not generated yet (session 021).
- **Classification:** 2xx ok; 3xx `Permanent` "check the base URL" (never followed); 401/403 `Auth`; 429 `RateLimited`; 408/5xx `Transient`; other 4xx `Permanent`; network errors and timeouts `Transient`.
- **What we send:** `artist_name`, `track_name`, `release_name`, and only documented `additional_info` keys: `submission_client: "chorus"`, `submission_client_version`, `media_player` (the client that played it), `duration_ms`, `recording_mbid`, `release_mbid`, `artist_mbids`, `isrc`, `tracknumber`.

### Last.fm (`lastfm.rs`)
- Facts from the [scrobbling guide](https://www.last.fm/api/scrobbling), [track.scrobble](https://www.last.fm/api/show/track.scrobble) and [mobile auth §4 (signatures)](https://www.last.fm/api/mobileauth) (read 2026-12-08; the other last.fm/api pages answered 402 to the fetcher and were cross-checked against pylast and rustfm-scrobble):
  - writes are `POST` to `/2.0/`, form-urlencoded UTF-8, signed, with `sk`; up to **50** scrobbles per request in array notation `artist[i]`, `track[i]`, `timestamp[i]` (start, Unix seconds, UTC), `album[i]`, `albumArtist[i]`, `duration[i]` (s), `trackNumber[i]`, `mbid[i]`;
  - **signature:** parameters sorted by name **in byte order** (`artist[10]` before `artist[1]`, the docs warn), `<name><value>` concatenated, the shared secret appended, MD5, lowercase hex. `format` and `callback` are not signed. Unit test against an independently computed vector, and every mock request's `api_sig` is re-verified;
  - "No matter what the HTTP status code is, you must inspect the content of the response": the lfm error code wins over the status;
  - retry on lfm **11** (offline) and **16** (temporarily unavailable); **9** (invalid session key) means re-authenticate; all others mean the request was malformed. We also treat **8** (operation failed) as transient and **29** (rate limit) as `RateLimited` (pylast does the same), and **4, 10, 13, 14, 15, 26** (auth failed, bad API key, bad signature, token problems, suspended key) as `Auth`: they need someone to fix credentials. On a write, **10, 13 and 26** are the installation's fault, so the listen waits (`Transient`) and Last.fm pauses (SCROBBLES.md question 21); a bare HTTP 401/403 without a Last.fm error is a proxy or a block page: `Transient`;
  - **ignored scrobbles** come back `ok` with a per-scrobble `ignoredMessage` code: 1 artist filtered, 2 track filtered, 3 timestamp too old, 4 too new → `Permanent` for that listen; **5 daily limit** → `RateLimited` until the next UTC midnight. `scrobble` is an object for one and an array for several (both handled). If the answer lists fewer scrobbles than sent, it counts as all accepted only when `@attr.accepted` says so; otherwise `Permanent` with the reason (never silently re-sent: a duplicate scrobble can't be removed, Last.fm has no delete).
- **Free API keys (since 2026-12-01):** Last.fm restricts API keys of free (non-Pro) accounts to scrobbling and now playing; `user.getRecentTracks` needs Pro (multi-scrobbler's docs, citing Last.fm's support forum). Forwarding is unaffected; fetching a history through `recent_tracks_page` may be refused, so imports should use an export file.
- **Getting a session key: web auth, not `auth.getMobileSession`.** `get_token` → the person opens `auth_url(token)` (`https://www.last.fm/api/auth/?api_key=…&token=…`) and approves → `get_session(token)` → `{name, key}`. Why: chorus never handles the Last.fm password (getMobileSession sends it in plain form to Last.fm through us, and is documented "for standalone mobile devices only"). Session keys have an "infinite lifetime by default" until the person revokes the app. The UI for this comes with the settings page (M6); until then a `chorusd` subcommand can print the URL and wait.
- **The API account** (key + shared secret) belongs to the installation: the owner creates one at last.fm/api/account/create and gives chorus the files (open question 2).

### Imports (`import/`)
- **`ExternalListen`** holds raw facts: `artist` (one credit string; never blank), `artists` (Maloja's list), `title`, `release`, `release_artist`, `duration` (track length), `played` (how much was played), `track_number`, MBIDs and ISRC **as text** (`to_listen_text()` parses them into the domain's `ListenText`, dropping invalid ones), LB's `mapped_recording_mbid` kept apart from the submitted one (LB ranks the submitted MBID first), `lb_msid`, `client`, `spotify` facts, and `original` (the row's JSON).
- **`ListenTime`** makes the formats' disagreement a type: `Started` (LB, Last.fm), `Ended` (Spotify's `ts`), `Recorded` (Maloja's `time`, which Maloja doesn't define as start or end). `start_estimate(played)` gives the start for dedup.
- **`ImportReport`**: rows read, listens, skips counted by `SkipReason` (`Unreadable`, `NoArtist`, `NoTitle`, `NoTime`, `BadTime`, `NowPlaying`, `Podcast`, `Audiobook`, `NotMusic`, `NoTrackMetadata`, `TooShortToCount`, `TooLarge`), and the first 20 skips with row number and detail. A malformed *file* (broken JSON structure, an unreadable zip, the wrong format) is an `ImportError`; a bad *row* is a skip.
- **Streaming:** `json_stream` reads a top-level array, or an array at a key path of a top-level object (Maloja's `scrobbles`, Last.fm's `recenttracks.track` or `track`), item by item over a 64 KiB `BufReader`; JSON lines are read capped at 1 MiB per line. A test feeds 100,000 generated Spotify rows (~14 MB) through a lazy reader and checks the first row arrives after less than 64 KiB has been read.
- **Items are capped too** (session 004, night hardening; was open question 24 in SCROBBLES.md): an item (array element, Last.fm page, one track of a one-page file) is held only up to `MAX_ITEM` = **4 MiB** (a ListenBrainz listen is ≤ 10 KiB, a Last.fm page of 200 extended tracks ~0.5 MiB). A bigger one is read past without being held and counted as the skip `TooLarge` with its size; the rows after it still import. How: a small structural scanner (`Scanner`: strings, escapes, nesting depth) finds where each value ends and keeps at most cap + 1 bytes; a kept item is then validated by serde_json, exactly as before (a malformed item is still a file error). Why not serde's streaming deserializer, as before: its `RawValue` buffers a whole item before the caller learns its size. Keys outside the target path are skipped unread and only checked for balance (serde used to validate them; a file broken there still fails, by imbalance). A one-object Last.fm file used to be read whole; its tracks are now streamed one by one. Tests generate the oversized items lazily (`std::io::repeat`), never as committed files.
- **Times** accept integer or fractional seconds, as numbers or strings, within 1970–2100 (a millisecond value by mistake is `BadTime`, not a date in 55,000 AD).

| Format | Files | Shape (verified at the source) | Notes |
|---|---|---|---|
| ListenBrainz (current) | `listenbrainz_<user>_<ts>.zip` | `user.json`, `feedback.jsonl`, `pinned_recording.jsonl`, `listens/<year>/<month>.jsonl`; a line is `{"inserted_at", "listened_at", "recording_msid", "track_metadata": {artist_name, track_name, release_name, additional_info, mbid_mapping}}` | `listened_at` is written from a Python float (`1700000000.0`); `mbid_mapping` may be `null` |
| ListenBrainz (bare / old) | `*.jsonl`, or one JSON array | the same objects | told apart by content (zip magic, `[`, `{`), not by name |
| Last.fm | one `user.getRecentTracks` page, or an array of pages (`{"recenttracks": …}` or the bare `{"track": […]}`) | `artist{#text|name, mbid}`, `name`, `mbid`, `album{#text, mbid}`, `date{uts}`; numbers as strings, `""` for no MBID; one track → an object | the now-playing entry (no date) is skipped; the client's `recent_tracks_page(user, page, from, to)` fetches 200 per page with `extended=1`, `total_pages()` says how many |
| Maloja | `maloja_export_<date>.json` | `{"maloja": {"export_time"}, "scrobbles": [{time, track{artists[], title, album{albumtitle, artists[]}|null, length}, duration, origin, extra, rawscrobble}]}` | `artist` = the list joined with ", " |
| Spotify | `Streaming_History_Audio_*.json` (not `…_Video_*`) | rows with `ts`, `ms_played`, `master_metadata_*`, `spotify_track_uri`, `episode_*`, `audiobook_*`, `reason_start`, `reason_end`, `shuffle`, `skipped`, `offline`, `incognito_mode`… | see below |

| YouTube Music | Google Takeout's zip, or the history JSON out of it | one array, newest first: `header`, `title` ("Watched …"), `titleUrl`, `subtitles[0].name` (the channel), `time` | see below [G-227] |

### YouTube Music: what a row is, and which count
There is no API for the history: it comes from Google Takeout, where a person has to choose **JSON** (it gives HTML otherwise; a web page is refused with that advice).
- **Which rows:** those opened in YouTube Music. The other videos, and searches, are `NotMusic`; a video that is gone says nothing about itself (`NoTrackMetadata`).
- **The title** has "Watched" around it in the account's language. chorus knows no list of languages: what every title of the file shares, in whole words, before or after, is what Google put there.
- **The artist** is the channel without " - Topic" (a label's own upload). For another channel a title "Artist - Song" is believed.
- **How long it played isn't said**, but the next song's start is. Followed within 15 s: skipped, no listen. Within 4 minutes: the gap is `played`, judged like Spotify's. Longer: a listen.
- The shape comes from public descriptions of the file; no real export has been read yet.

### Spotify: which rows count, and why
- Spotify's own page (["Understanding my data"](https://support.spotify.com/us/article/understanding-my-data/)) describes the fields in prose only and says the timestamp is "when the stream ended in UTC"; the field names come from public tooling (Koito) and the ReadMe shipped in the download.
- **Skipped:** podcasts (`episode_name` / `spotify_episode_uri`), audiobooks (`audiobook_title` / `audiobook_uri`), rows without track metadata (both names null: videos, removed tracks), and rows played **under 15 s**.
- **Why 15 s:** the listen rule (≥ 50 % or ≥ 4 min, track > 30 s) needs the track's length, which Spotify doesn't export. A track must be over 30 s to count, so it needs over 15 s played; anything shorter can never be a listen. `Options { keep_short_plays: true }` keeps those rows (for skip statistics later). [G-056]
- **Everything else is passed on with its raw facts** (`played`, `reason_start`, `reason_end`, `skipped`, `shuffle`, `offline`, `incognito`) and `ListenTime::Ended`. The **core** decides: once the row is linked to a recording with a known length, it applies `counts_as_listen(played, duration)`; `played ≥ 4 min` counts in any case. Unlike Koito, a song ended with "next" after 3 of its 4 minutes is a listen.
- **Privacy:** `ip_addr`, `ip_addr_decrypted`, `user_agent_decrypted` and `username` are removed from `original` before it leaves the parser.

## Failure modes
| What happens | What chorus does |
|---|---|
| LB or Last.fm down, timeouts, 5xx | `Transient`: the outbox backs off (30 s doubling, ≤ 6 h) and never gives up |
| LB rate window used up / 429 | `RateLimited { until }` from `X-RateLimit-Reset-In` or `Retry-After`; calls before then are refused locally, nothing sent |
| Last.fm daily scrobble limit (ignored code 5) | `RateLimited` until the next UTC midnight |
| Revoked LB token / Last.fm session (401, lfm 9) | `Auth`: deliveries are held until the person reconnects |
| One malformed listen in an LB batch | bisected; only that listen fails (`Permanent`, with LB's message) |
| Last.fm ignores a scrobble (filtered, too old) | that listen `Permanent`, reason kept for the UI |
| A redirect (http→https, moved host) | `Permanent` "check the base URL"; never followed (a re-sent POST would lose its body, and the token could leak) |
| An export with broken rows | rows skipped and counted by reason; the file still imports |
| A truncated or corrupt file | `ImportError` with the row count reached; nothing half-imported is hidden (the core decides whether to keep what came before) |
| A 1 GB line in a JSONL | skipped as `Unreadable` without being held in memory |
| A 1 GB object in a JSON array, or a one-page Last.fm file of 100k tracks | the object is skipped as `TooLarge` (with its size) without being held; the page's tracks are streamed |
| A configured host answering with gigabytes | cut at the call kind's limit (`Ack` 1 MiB → transient, `Page` 4 MiB / `Catalogue` 16 MiB → permanent); error bodies cut at 64 KiB |
| Secrets in errors | error texts never include URLs (Last.fm reads carry the API key in the query) or credentials; `Secret` wraps tokens, keys and session keys |

## Tests (all against local mock servers; never the real services, never real credentials)
- **ListenBrainz** (`tests/listenbrainz_sink.rs`): single vs import and the token header and User-Agent; bisecting a bad listen out of 8 (each good listen accepted once); 401 → Auth, 503 → Transient, 400 → Permanent; too old refused without a request; 429 with `Reset-In` → `RateLimited` and the next call not sent; `Remaining: 0` closes the window; a 307 is not followed; `playing_now` has no timestamp; feedback by MBID and MSID; delete; finding a listen's MSID by time and text; validate-token valid/invalid.
- **Last.fm** (`tests/lastfm_sink.rs`): 60 listens → 50 + 10, form-encoded body only, every `api_sig` re-verified; per-scrobble ignores; lfm 9/11/16/29/6 and a 502 HTML page classified; no secret in any error; daily limit → next UTC midnight; one scrobble as an object; now-playing, love, unlove; nothing sent without a session; web auth (token → URL → session); the history fetch's query, unsigned, feeding the page parser.
- **Unit:** signature vector and byte-order sorting; LB chunking (2,500 → 1,000/1,000/500) and size limits; rate-limit headers; `Retry-After` both forms.
- **Imports:** each format from a small synthetic fixture under `crates/chorus-providers/tests/data/` (no real history): LB lines (float time, mapping, `duration` in seconds, `"3/12"`), the same listens via a generated zip and as an old array; Last.fm page (now playing, extended artist, blank artist), arrays of pages, single-track pages; Maloja (artists list, null album, bad time); Spotify (podcast, audiobook, no metadata, short, bad time, privacy stripping, `keep_short_plays`), the 100k streaming test; streaming helpers (arrays, keyed arrays, capped lines, BOM).

## Open questions for the owner
_Trimmed in session 004 (M2 wiring): former 1 (Spotify rows of unknown length) and 3 (how the two traits join, where credentials live) were settled with the conservative defaults and moved to [SCROBBLES.md](SCROBBLES.md#open-questions-for-the-owner) as questions 10 and 7._
1. ~~**Last.fm API account:**~~ **Answered: the installation key exists;** tests use a mock Last.fm. Was:  chorus needs an API key + shared secret for the installation. Create one at last.fm/api/account/create (name "chorus", no callback URL needed for the token flow), put the secret in a file and pass `--lastfm-api-key` / `--lastfm-secret-file` (docs/DEPLOY.md). (tuna's live credentials were not read or reused.) Should short plays (< 15 s) also be imported for skip statistics (`keep_short_plays`)?
2. ~~**Loving on ListenBrainz without a recording MBID:**~~ **Answered (2026-12-09): store the MSID, love by it** (SCROBBLES.md question 12). Was:  LB accepts feedback by MSID, which LB returns when a listen is submitted with `return_msid` (playing-now) or in exports. Should chorus store LB's MSID per listen (so a love can always reach LB), or only love linked recordings (today's behaviour: `Permanent` "needs the recording's MBID")? **Answered conservatively (session 004, overnight):** only by MBID; a like without one is a failed job with the reason, the like stays in chorus (SCROBBLES.md §Likes and deletes, open question 12). Deletes do learn the MSID, by reading the listen back (`find_msid`), since the submit answer carries none. **Session 004, later:** a like that is linked after the fact to a recording with an MBID is then sent to LB by that MBID, and a person's relink moves the feedback (SCROBBLES.md §Link management).
3. ~~**Maloja's `"Main • Feature"` artist strings:**~~ **Decided (owner delegated): split on `" • "` at import** (main artist + featured). Was:  split on `" • "` during import (Koito does), or leave to the core's normaliser for all sources? **Built in session 017** [G-138]: `import::maloja::names` splits track and album artists, and lists each name once ("Main • Feature" beside "Feature").
4. ~~**Last.fm's "timestamp too old" window**~~ **Answered: just mark them failed** (no warning); they stay in chorus and LB. Was:  (ignored code 3): multi-scrobbler reports it as about **2 weeks** (not documented by Last.fm, confirmed on its forums). Listens held longer than that (an outage, a revoked session nobody renewed) end up `failed`. Acceptable as "failed, shown in the UI", or should chorus warn when a Last.fm backlog gets older than ~10 days?



## Last.fm without Pro (2026-12-11)
Since 2026-12-01 Last.fm answers most read methods, and loves, with error 33 "Pro Required"
unless the API key's owner pays for Pro. Measured with the owner's key on 2026-12-11:
`artist.getInfo` and `user.getInfo` → error 33; `track.updateNowPlaying` → 200 OK. Developer
reports agree that `track.scrobble`, `updateNowPlaying`, `removeNowPlaying` and `auth.*` stay
free, while `track.love`/`unlove` and `user.getRecentTracks` need Pro. So **scrobbling to Last.fm
keeps working with the owner's own key**; loves and the API backfill don't [G-234]. Borrowing
another app's key (Pano Scrobbler embeds its own) is against Last.fm's API terms and is not an
option.

**What chorus does** (`AppStanding::needs_pro`, `WriteTx::note_loves`): the first love refused with
error 33 is noted on the account; its waiting loves are dropped (they stay in chorus), none is queued
for a week, and the account's owner gets one alert (`AlertDto::LovesNeedPro`) instead of a failed job
per love. After a week the next love asks again, in case the key's owner has Pro by then; a new API
account asks at once. `recent_tracks_page` refuses with "import an export file instead". Nothing in
chorus reads similar artists from Last.fm.
