# Scrobbles: the hub (M2)

_Written in session 004 (2026-12-08), when M2's core landed. The plan is [PLAN.md §2](../PLAN.md); the decision is [ADR 0005](../adr/0005-scrobble-hub.md).
The owner chose "hub + raw play events": every app posts to chorus, and chorus forwards to ListenBrainz and Last.fm._

## Prior art

Surveyed before writing code (owner's standing rule). Facts were checked against the primary sources on 2026-12-08; the URLs are listed with each.
Earlier notes: [research/02](../research/02-servers-scrobblers-recommenders.md) §2 and [research/04](../research/04-scrobble-projects-alistral-maloja-listendeck-koito.md).

| Project | Licence (checked) | What we take | What we avoid, and why |
|---|---|---|---|
| **ListenBrainz server** ([API](https://listenbrainz.readthedocs.io/en/latest/users/api/core.html), [JSON](https://listenbrainz.readthedocs.io/en/latest/users/json.html), [api.py](https://github.com/metabrainz/listenbrainz-server/blob/master/listenbrainz/webserver/views/api.py)) | GPL-2.0-**or-later** (README notice), so compatible | The **API contract**, reimplemented: `/1/submit-listens` (`single`, `playing_now`, `import`), `/1/validate-token`, `/1/user/{u}/playing-now`, `/1/user/{u}/listens`; limits (1,000 listens per request, 10,240 bytes per listen, `listened_at ≥ 1033430400`); the bodies (`{"status":"ok"}`, `{"code":…,"error":…}`, `{"code":200,"message":"Token valid.","valid":true,"user_name":…}`); the MSID idea (text identity apart from the recording) | The server itself (Spark, RabbitMQ, TimescaleDB: far too heavy). No code copied: the contract is small, and our types differ |
| **Last.fm Scrobbling 2.0** ([error codes](https://lastfm-docs.github.io/api-docs/codes); the official pages answered HTTP 402 to our fetcher, so the scrobble method shape is from the mirror and Maloja/LB compat) | API terms, not code | The rule (track > 30 s; ≥ 50 % or ≥ 4 min; timestamp = start); `track.scrobble` batches of 50; `track.updateNowPlaying`; error 16 and 11 are retryable, 9 (bad session) means re-auth, 29 is rate limiting; ignoredMessage codes 1–5 (5 = daily limit, retry later) | Signing checks on our ingress: we can't know a client's shared secret (Pano's is in its binary), so like LB we authenticate by the session key alone |
| **Audioscrobbler 1.2.1** ([submissions](https://www.last.fm/api/submissions)) | protocol | Nothing yet | **Skipped in M2.** Every client the owner uses speaks LB or 2.0 (Pano, Web Scrobbler, multi-scrobbler, Symfonium via Subsonic). LB and Maloja still serve it for old desktop players (VLC, Audacious); add it if one turns up. It is a handshake + form posts, a day's work |
| **Maloja** ([API.md](https://github.com/krateng/maloja/blob/master/API.md)) | GPL-3.0 | The **split rule**, reimplemented: "the first scrobble should be submitted as a scrobble with the duration of the full track length," and the remainder is judged again by the same rule; compat endpoints where the API key goes in the token/password field and the username is ignored | Its string-only artist model (we keep MBIDs and credits) |
| **Koito** ([repo](https://github.com/gabehf/Koito)) | MIT | Names as aliases (already in the store), importers later in M2, relaying = our outbox | Its listen primary key `(track_id, listened_at)`, which silently drops a second listen in the same second: chorus uses a surrogate id and a ±30 s window |
| **multi-scrobbler** ([duplicates](https://foxxmd.github.io/multi-scrobbler/configuration/duplicates/), [LB client](https://foxxmd.github.io/multi-scrobbler/configuration/clients/listenbrainz/)) | MIT | The duplicate model: compare a new play with existing scrobbles near it in time; "close" timestamps (≤ 10 s for most sources, 60 s for Subsonic), and **"fuzzy": the timestamp near the other's time *plus the track duration*** (one client stamps the start, another the end). It also reads back the target's recent scrobbles, so chorus serves `GET /1/user/{u}/listens` | Its weighted Levenshtein/Dice text score: we use exact normalised keys plus recording links, which is explainable and needs no threshold tuning. Text similarity can come back with the MusicBrainz resolver (M4) |
| **Navidrome** ([scrobbling](https://www.navidrome.org/docs/usage/features/scrobbling/)) | GPL-3.0 | Subsonic `scrobble` semantics (`submission=false` = now playing), per-user LB/Last.fm agents with a configurable LB base URL, a scrobble filter that still counts plays locally | Its buffer retries with no typed error classes (from reading its source in an earlier session; not re-verified) |
| **Alistral** ([repo](https://github.com/RustyNova016/Alistral)) | MIT | Linking per MSID so one fix relinks every listen; the `unlinked` and `wrong-mapping` reports become a UI page | — |
| **Web Scrobbler** ([listenbrainz-scrobbler.ts](https://github.com/web-scrobbler/web-scrobbler/blob/master/src/core/scrobbler/listenbrainz/listenbrainz-scrobbler.ts)) | MIT | What a client needs: its custom LB URL replaces the **full** `submit-listens` URL; success only if the body says `"status": "ok"`; 400 and 401 are both reported as auth errors; sends `release_artist_name`, `submission_client`, `music_service_name`, `duration` (seconds) | — |
| **Pano Scrobbler** | GPL-3.0 | "Custom ListenBrainz": a base URL plus a token (Tapedeck documents `http://host:8080`, Maloja `…/apis/listenbrainz/`), so chorus answers under `/1/` at the root | — |
| **Tapedeck** ([codeberg](https://codeberg.org/abksh/tapedeck)) | AGPL-3.0 | Confirmation that a Rust LB-compatible core API is enough for Pano, Web Scrobbler, multi-scrobbler | Too young to depend on |

**Crates considered:** `listenbrainz` (InputUsername) is a *client* library; its request types would have to be mirrored for a server anyway, and our ingress must be lenient where a client library is strict (numbers sent as strings, unknown keys). We write the ~100 lines of serde types ourselves. `rustfm-scrobble` is a client too; the outgoing Last.fm client is the other M2 agent's work in `chorus-providers`.
**Why write the core ourselves:** nothing reusable exists as a library; the rules are short and must sit on chorus-domain's types (`HeardMs`, `MessyKey`, `Match`, `RetryClass`).

## The model

### Two levels (ADR 0005)
1. **`PlayEvent`** (raw, append-only; `chorus_domain::listen`): `{device, play, seq, at, kind}` with `kind = Started{at} | Paused{at} | Resumed{at} | Seeked{from,to} | Ended{at, reason: Completed|Skipped|Stopped|Error}`.
   - `play` (`PlayId`) is a UUID the client mints per playthrough, so an offline client can send a week of events later under the ids it chose then.
   - `seq` (`EventSeq`) is the client's counter within a play. Events are ordered by it, never by wall time (phone clocks jump). A resent event has the same `(play, seq)`, and the store ignores it.
   - `device` comes from the credential, never from the body.
2. **Listens** (derived; `NewListen`): created when a play crosses the threshold, or submitted already counted by an external client.

### The listen rule (`judge`, a pure function)
- `PlayAccumulator` is the only producer of `HeardMs`. Between two events, heard time is the position advance, **capped by the wall-clock time that passed + 2 s** (a client can't over-report). Pauses add nothing; a seek counts up to where it left from.
- `counts_as_listen(heard, len)`: the track is longer than 30 s, and ≥ 50 % of it or ≥ 4 min was heard. With an unknown length, 4 min.
- **Maloja's split** (`listens_in`): each whole track length heard is one listen, and a remainder that passes the rule by itself is one more. A straight play plus clock slack stays one; a loop played two and a half times is three. At most 20 per play. Listen *n* is stamped `start + n × length`.
- `judge(events, len)` sorts by `seq`, drops repeated `seq`s, accumulates. **Unreported time is never heard:** an open play counts up to its last event. So the play is judged again on every batch, and new listens are emitted only for the count above what was already emitted (`play.listens_emitted`): sending events in pieces, or twice, never makes extra listens.
- Property tests: heard ≤ wall time + slack; any order and any resends give the same verdict; a pause/resume pair with a huge gap changes nothing; tracks ≤ 30 s never count; more heard never counts less.

### Listens
- **`ListenText`**: what was submitted, trimmed: `artist`, `title`, `release` (required: artist and title, ≤ 1,000 characters each), plus `release_artist`, `track_number`, `duration`, `recording_mbid`, `release_mbid`, `artist_mbids`, `isrc`, `client`. Kept forever, so a link can always be redone.
- **`MessyKey`**: a 128-bit blake3 hash of the normalised (artist, title, release). Normalisation: NFKC, lowercase, every non-alphanumeric is a separator. Derived from the text, never stored apart from it.
- **`ListenOrigin`**: `Played{device}` (chorus counted it) | `External{client}` (the client counted it: LB API, Audioscrobbler, Subsonic `scrobble`) | `Imported{source: listenbrainz|lastfm|maloja|spotify}`. Each case carries exactly what it needs; the store's CHECK mirrors that.
- **Forwarding:** `Played` and `External` go to the outbox; **imports never do** (the history is already where it came from, and replaying years of it would flood the account).

### Linking (`chorus_domain::link`)
- A link is per **MessyKey**: `listen_link(user, key) → recording, method, confidence, why`. Every listen with that key follows it, so fixing one fixes all.
- `LinkMethod`, strongest first: `manual` (1.0, never overwritten by the resolver) → `library` (1.0: our own track was played) → `mbid` (0.99) → `isrc` (0.95) → `library_text` (0.8). The resolver only replaces a link with an equal or stronger one.
- Resolver v1 (`chorus_services::scrobble::resolve`, no network): MBID in the library → ISRC on exactly one library recording → normalised (artist, title) equal to exactly one library recording (any title alias; the submitted artist may be the whole credit or its first part at a word boundary, so "Metric" finds "Metric feat. Brie Larson"), narrowed by the release when that leaves one. Ambiguous text stays unlinked: an honest "don't know" beats a wrong link. **Seam:** a MusicBrainz search step goes after these in M4.
- It runs **before** a submitted listen is stored, so its link also counts for dedup. `resolve::link_unlinked(user)` retries every unlinked key (to run after a scan adds recordings; not scheduled yet).
- A library play (our client, or a Subsonic `scrobble` of our track id) links its key with method `library` at once.

### Dedup (`same_listen`)
Two listens are one if they are **of the same thing** (same MessyKey, the same artist and title ignoring the release, or linked to the same recording) and:
- they are within **±30 s** (below the shortest countable track, so two real plays never fall inside it), whoever sent them; or
- they came from **different sources** and are less than one track length apart (multi-scrobbler's "fuzzy" case: Pano stamps the start, a Subsonic app without `time` stamps the end).

The release-less comparison came from a test of the real flow: our client sends the album, Pano (reading the phone's notification) usually doesn't, so their keys differ.

The store enforces it inside the write transaction: it reads the user's listens within ±1 h of the new one (at most 1,000, nearest first), applies `same_listen`, and either inserts or returns the existing id. Tracks longer than an hour only dedup within that hour. **Why in the store and not a UNIQUE index:** a time window can't be an index constraint, and the single writer (ADR 0008) makes check-then-insert atomic. The surrogate `listen.id` means two genuinely different same-second listens (two users, two tracks) are never collapsed, unlike Koito's primary key.

### Outbox (`chorus_domain::outbox`)
One delivery per (listen, sink). `Delivery::after(outcome, now)` is the only transition:

| From | Outcome | To |
|---|---|---|
| pending | accepted | **sent** (final; the acknowledgement is stored) |
| pending | transient | pending, `next_at = now + backoff` (30 s doubling, capped at 6 h; never gives up) |
| pending | rate limited until T | pending, `next_at = max(T, now + backoff)` |
| pending | permanent (bad data, ignored by the service) | **failed** (final, reason kept) |
| pending | auth | **held** until the user fixes the credentials (`release` makes it due again) |
| sent / failed / held | anything | unchanged |

A property test checks that once sent, a delivery stays sent whatever happens.


**The worker** (`chorus_services::scrobble::outbox::deliver_due`): one pass claims every due delivery of a sink (pushing `next_at` out by a 5-minute lease, so a crash mid-send retries after the lease), groups them per user, submits batches of `Sink::max_batch()` (ListenBrainz 1,000, Last.fm 50), and stores each outcome in one transaction. A sink that answers for fewer listens than it was sent gets the missing ones treated as transient.
**Never twice:** `settle` refuses to change a `sent` row, the acknowledgement is written in the same transaction (`sink_ack`), and `claim_due` skips any listen with an acknowledgement. The one remaining window is a crash after the service accepted and before our commit: the listen goes again after the lease. ListenBrainz and Last.fm both treat an identical (user, time, track) as the same scrobble, so that resend is harmless.
**Which listens:** those stored while the user has the sink enabled (`scrobble_sink`), from origins `played` and `external`. Enabling a sink later does not replay history.
**The seam:** `ScrobbleSink { sink(), submit(user, listens) -> Vec<Outcome>, now_playing(user, text) }`, implemented by the HTTP clients in `chorus-providers` (built by the other M2 agent); tests use a scripted fake. The pass is not scheduled in `chorusd` yet, because no sink exists on main.

## Ingress

All of it ends in `chorus_services::scrobble::Scrobbles`; one instance is shared by every adapter, so "now playing" is the same wherever it was reported.

| Endpoint | Crate | Credentials | Does |
|---|---|---|---|
| `POST /1/submit-listens` (`/1/submit-listens/` too) | chorus-lb | `Authorization: Token <device key>` with scope `scrobble` | `single`/`import` → External listens (one transaction; one bad listen refuses the batch); `playing_now` → now playing (`?return_msid=true` gives the key as a UUID-shaped `recording_msid`) |
| `GET /1/validate-token` | chorus-lb | header, or `?token=` | `{"code":200,"message":"Token valid.","valid":true,"user_name":…}`; a bad or scope-less key: 200 with `valid:false`; none: 400 |
| `GET /1/user/{u}/listens?count&min_ts&max_ts` | chorus-lb | a key **of that user** (LB: public) | newest first, exclusive bounds, not both, `count` ≤ 1,000 (default 25); multi-scrobbler reads it to spot duplicates |
| `GET /1/user/{u}/playing-now` | chorus-lb | a key of that user (LB: public) | `payload{count, user_id, playing_now:true, listens}` |
| `POST /2.0/` (`GET` too) | chorus-lb | `auth.getMobileSession(username, password = device key)` → session key = that key | `track.scrobble` (≤ 50, `artist[i]`…; ignored codes 1/2/4 per item; duplicates count as accepted), `track.updateNowPlaying`; XML unless `format=json`; errors `{"error":code,"message"}` with 403/400/500 |
| `GET /rest/scrobble?id&time&submission` | chorus-subsonic | the app's own Subsonic credentials, scope `scrobble` | `submission=true` (default): an External listen of our track, linked at once, stamped `time` (ms) or, without it, one track length before now; `submission=false`: now playing only |
| `POST /api/plays` | chorus-api (OpenAPI tag `scrobbles`) | `Bearer <device key>`, scope `scrobble`; **a device, not a browser session** | raw `PlayEvent`s of one or many plays (≤ 10,000 events); answers per play: `heard_ms`, `ended`, `listens_total`, `new_listens`, `new_events` |
| `GET /api/listens?before&limit` | chorus-api | scope `scrobble` (session or device) | the user's listens, newest first, with origin and linked recording |

**Leniency** (clients differ, and a lost scrobble is worse than an odd one): LB numbers may be strings, the body is read whatever its `Content-Type`, an unparseable MBID or ISRC in `additional_info` is dropped instead of refusing the listen, `Token` and `Bearer` are both accepted. **Strictness:** LB's limits (1,000 listens, 10,240 bytes per listen, `listened_at ≥ 1033430400`) and anything more than a day in the future are refused with LB's messages.
**Not built:** Audioscrobbler 1.2 (no client of the owner's needs it; see Prior art), Last.fm's browser auth flow (`auth.getToken`/`getSession`), LB's `delete-listen`, feedback and `listen-count`.

## Pointing the apps at chorus

First create one key per app: `chorusd --db chorus.db device add --name "Pano Scrobbler" --kind scrobbler` (it prints the key once; `--kind scrobbler` gives only the `scrobble` scope).

- **Pano Scrobbler** (Android): in its accounts, add a custom ListenBrainz(-compatible) server. API URL: `https://<chorus>/` (Pano appends `1/…`). Token: the key. Remove the direct Last.fm/ListenBrainz accounts from Pano, or every play reaches the services twice (chorus forwards them).
- **Web Scrobbler** (browser): in its ListenBrainz account options, set the custom API URL to `https://<chorus>/1/submit-listens` (it wants the full URL) and the key as the user token.
- **multi-scrobbler**: a ListenBrainz *client* with `url: https://<chorus>/`, `token: <key>`, `username: <your chorus user name>`. It reads `/1/user/<name>/listens` to avoid duplicates, which needs that name.
- **Symfonium / Feishin / other Subsonic apps**: nothing to set up; turn on scrobbling to the server in the app's settings. Their own Subsonic device key already carries `scrobble`. Turn off any direct Last.fm/ListenBrainz scrobbling in the app.
- **Last.fm-only clients** (GNU FM / "Last.fm-compatible" option): API URL `https://<chorus>/2.0/`, username = your chorus user, password = the key.
- **Behind the Authelia gate** (`oidc-gated` on homeserver): these apps can't log in to Authelia; they come in over WireGuard or homeserver's `apiBypass`, exactly like the Subsonic apps (AUTH.md §Deployment modes). chorus still requires the key.

Menu names were not checked against the apps; the URL shapes were (Web Scrobbler's source; Pano setups documented by Tapedeck, Maloja and Koito). Revoke a key with `chorusd device revoke <id>` (ids from `chorusd device list`).

## Failure modes

| What happens | What chorus does |
|---|---|
| A client resends a batch (timeout, reconnect) | Play events: ignored by `(play, seq)`. Listens: `same_listen` returns the stored one; the client still gets `ok` |
| The same play from two apps (Pano + Symfonium) | One listen: same key, artist+title or linked recording, within 30 s, or within one track length across different sources |
| A client clock far off | Play events are ordered by `seq`, never by time; heard time is capped by the wall-clock gaps between events; listens more than a day ahead are refused; older than 2002 too (LB's rule) |
| A seek to the end of a track | Not heard: heard time counts position *advance* between events only up to the seek's `from` |
| A crashed player that never sends `ended` | The play counts up to its last event; nothing unreported is heard |
| ListenBrainz/Last.fm down for days | Deliveries stay pending with backoff (30 s → 6 h); nothing is lost or failed |
| A revoked LB token / Last.fm session | Deliveries become `held`; `release_held` after the user fixes the credentials (UI later) |
| A listen the service rejects as invalid | `failed`, with the reason kept for the UI |
| chorus crashes after the service accepted, before our commit | Sent again after the 5-minute lease; both services dedup an identical scrobble |
| A rescan removes a recording | Its links cascade away; listens keep their text and are linked again when it returns |
| A key without `scrobble` (Atlas) | LB: 401 / `valid:false`; Last.fm: error 4 or 9; native API: 403 |

## Open questions for the owner

Conservative choices were made so work could continue; each is cheap to change.
1. **`/1/user/{u}/listens` and `playing-now` need the user's own key** (ListenBrainz makes them public). Keep private, or make "now playing" public for a profile page?
2. **Subsonic `submission=false` records no play event**, only "now playing" (as Navidrome). PLAN §2 listed it as a PlayEvent source, but a start without any later event adds a dangling play; skip detection for Subsonic apps can be derived from now-playing-without-listen later if wanted.
3. **Imports are never forwarded** to ListenBrainz/Last.fm. A Spotify history import might be one you *do* want on Last.fm. Per-import opt-in?
4. **Enabling a sink does not replay history.** Backfill on request (e.g. "send my last 2 weeks")? Last.fm refuses scrobbles older than ~2 weeks anyway.
5. **Browser sessions can't post play events** (no device). The M6 web player should register a device per browser on first play; agree?
6. **Links are per user.** With one owner this changes nothing; for several users, should a link found by MBID/ISRC be shared?

_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M2: prior art and model)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M2: ingress, outbox worker, app setup, failure modes, open questions)._

