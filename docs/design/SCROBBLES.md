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
| **multi-scrobbler** ([duplicates](https://foxxmd.github.io/multi-scrobbler/configuration/duplicates/), [LB client](https://foxxmd.github.io/multi-scrobbler/configuration/clients/listenbrainz/)) | MIT | The duplicate model: compare a new play with existing scrobbles near it in time; "close" timestamps (≤ 10 s for most sources, 60 s for Subsonic), and **"fuzzy": the timestamp near the other's time *plus the track duration*** (one client stamps the start, another the end). It also reads back the target's recent scrobbles, so chorus serves `GET /1/user/{u}/listens` | Its weighted Levenshtein/Dice text score: we use exact normalised keys plus recording links, which is explainable and needs no threshold tuning. Text similarity came back with the MusicBrainz step (§Matching), for linking only, never for dedup |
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
- **A song that moves between devices is one playthrough** (`continues`): a play that starts mid-song, within 10 s of where another play of the same recording stood, at most a day later, carries that one on. Their heard time is added up, the rule judges the sum, and the listens either made already are taken off; the listen is stamped with the first start. The chain is found anew for every batch, so it doesn't matter which device reports first. Why: each browser tab, and each device, names its own play; a ten-minute song moved half way passed the 4-minute rule twice (seen in the owner's history), and one moved twice could miss it altogether. A play that ended *completed*, or one begun at the start, is never carried on.
- Property tests: heard ≤ wall time + slack; any order and any resends give the same verdict; a pause/resume pair with a huge gap changes nothing; tracks ≤ 30 s never count; more heard never counts less.

### Listens
- **`ListenText`**: what was submitted, trimmed: `artist`, `title`, `release` (required: artist and title, ≤ 1,000 characters each), plus `release_artist`, `track_number`, `duration`, `recording_mbid`, `release_mbid`, `artist_mbids`, `isrc`, `client`. Kept forever, so a link can always be redone.
- **`MessyKey`**: a 128-bit blake3 hash of the normalised (artist, title, release). Normalisation: NFKC, lowercase, every non-alphanumeric is a separator. Derived from the text, never stored apart from it.
- **`ListenOrigin`**: `Played{device}` (chorus counted it) | `External{client}` (the client counted it: LB API, Audioscrobbler, Subsonic `scrobble`) | `Imported{source: listenbrainz|lastfm|maloja|spotify}`. Each case carries exactly what it needs; the store's CHECK mirrors that.
- **Forwarding:** `Played` and `External` go to the outbox; **an import does only when it asks to** (question 3; the history is already where it came from, and replaying years of it would flood the account).

**Where and how it was heard** (2026-12-22): the history names the device ([G-390]), whether chorus's own play
was skipped and how much of it was heard ([G-391]), and the page and service it was heard at ([G-257]):
`listen.page` and `listen.service`, from ListenBrainz's `origin_url` and `music_service` (submitted or
imported), and for a stream chorus played its public page. Both go to ListenBrainz too; Last.fm has no such
field. Only `http(s)` pages are kept. A play skipped before it counts is no listen: it is told in the
statistics ("Skipped early", `GET /api/listens/songs?by=skipped`) [G-056].

### Linking (`chorus_domain::link`)
- A link is per **MessyKey**: `listen_link(user, key) → recording, method, confidence, why`. Every listen with that key follows it, so fixing one fixes all.
- `LinkMethod`, strongest first: `manual` (1.0, never overwritten by the resolver) → `library` (1.0: our own track was played) → `mbid` (0.99) → `isrc` (0.95) → `library_text` (0.8) → `musicbrainz` (score × 0.9, see "Matching"). Which link wins is decided by the method's **rank**, not its confidence: the resolver only replaces a link with a stronger *method* (`LinkMethod::rank`), so an exact text match in our own library beats any fuzzy MusicBrainz score.
- Resolver v1 (`chorus_services::scrobble::resolve`, no network): MBID in the library → ISRC on exactly one library recording → normalised (artist, title) equal to exactly one library recording (any title alias; the submitted artist may be the whole credit or its first part at a word boundary, so "Metric" finds "Metric feat. Brie Larson"; when nothing matches, a submitted credit is tried without its guests, so "ALI feat. AKLO" finds "ALI" [G-085]), found by the normalised title (`recording_alias.title_key`, question 27) and narrowed by the release when that leaves one. Ambiguous text stays unlinked: an honest "don't know" beats a wrong link.
- **Playlist entries** (`match_hints`) ask one thing more when the resolver and the ISRC find nothing: the one song of this title, within 2 s of this length, whose artist is written otherwise (`chorus_domain::other_script`): the same letters with other separators, or a name in a script that shares nothing with the other (照井順政, Yoshimasa Terui). Without a dictionary only title and length say that it is the same person, so with another script the title must be a telling one (not one short Latin word) or the album the same, and two songs that fit are left to a person. Listens don't: a wrong link there changes a history.
- Step 4, **MusicBrainz** (session 004, off by default): a background sweep asks MusicBrainz about what the library steps left, scores the answers, caches the verdict per text and links when the library has the recording. See "Matching" below.
- A person's decisions (link by hand, unlink, keep unlinked) are in "Link management".
- It runs **before** a submitted listen is stored, so its link also counts for dedup. **Cost per distinct text, not per listen:** `resolve::FindCache` remembers `find`'s answer per (key, recording MBID, ISRC), its whole input; `Scrobbles::submit` uses one per request, `chorusd import` one per file (`submit_with`), so 100k imported listens of ~24k texts make ~24k lookups (night hardening; equivalence tested). `resolve::link_unlinked_all` retries every user's unlinked keys after each finished scan (`chorusd scan`, `chorusd serve --scan`), since the scan may have added the recording.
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
| pending | rate limited until T | pending, `next_at = max(T, now + backoff)`; until T nothing is sent to that account, not even a new listen [G-457] |
| pending | permanent (bad data, ignored by the service) | **failed** (final, reason kept) |
| pending | auth | **held** until the user fixes the credentials (`release` makes it due again) |
| sent / failed / held | anything | unchanged |

A property test checks that once sent, a delivery stays sent whatever happens.


**The worker** (`chorus_services::scrobble::outbox::deliver_due`): one pass claims every due delivery of a sink (pushing `next_at` out by a 5-minute lease, so a crash mid-send retries after the lease), groups them per account, submits batches of `Sink::max_batch()` (ListenBrainz 1,000, Last.fm 50), and stores each outcome in one transaction. A sink that answers for fewer listens than it was sent gets the missing ones treated as transient.
**Never twice:** `settle` refuses to change a `sent` row, the acknowledgement is written in the same transaction (`sink_ack`), and `claim_due` skips any listen with an acknowledgement. The one remaining window is a crash after the service accepted and before our commit: the listen goes again after the lease. ListenBrainz and Last.fm both treat an identical (user, time, track) as the same scrobble, so that resend is harmless.
**Which listens:** those stored while the account is enabled (`scrobble_account.enabled`), from origins `played` and `external`, queued once per enabled account (a person may have several of one protocol: listenbrainz.org and a Koito server; [REFACTOR-scrobble-accounts.md](../history/REFACTOR-scrobble-accounts.md)). Enabling an account later does not replay history; connecting one may (`backfill_since`, which leaves out listens imported from that same service at its home address).
**The seam:** `ScrobbleSink { sink(), submit(account, listens) -> Vec<Outcome>, now_playing(user, text), run_job(account, job) }`, one per protocol, implemented in `chorus-server` by `AccountSink` over the per-account HTTP clients of `chorus-providers` (next section); service tests use a scripted fake.
**Which accounts:** only enabled ones: `claim_due` leaves a switched-off account's deliveries pending, untouched, until it is on again.

## Matching: the MusicBrainz step

_Added in session 004 (M2, overnight). The resolver's step 4, behind the seam the core already had._

### Prior art (surveyed 2026-12-09)
| What | Licence (checked) | What we take | What we avoid, and why |
|---|---|---|---|
| **ListenBrainz MBID mapper** ([`mbid_mapper.py`](https://github.com/metabrainz/listenbrainz-server/blob/master/listenbrainz/mbid_mapping_writer/mbid_mapper.py), [`matcher.py`](https://github.com/metabrainz/listenbrainz-server/blob/master/listenbrainz/mbid_mapping_writer/matcher.py), [docs](https://listenbrainz.readthedocs.io/en/latest/developers/mapping.html); read at the source) | GPL-2.0-**or-later** (LICENSE header "version 2 … or (at your option) any later version"): compatible | The **rules**, reimplemented in Rust: fold names (`unidecode`, lowercase, drop punctuation); compare artist and recording by **Levenshtein edit distance**: both 0 = `exact_match`, both ≤ 2 = `high_quality`, ≤ 5 = `med_quality`; **detuning** ("Glory Box feat. Sloppy Jo" → "Glory Box": cut from the first `(`, `[`, ` ft `, ` feat. `, ` featuring `, ` - `; artists also from `,`, ` & `, ` with `), and a match found only detuned is at best `low_quality`; search again detuned when the full text finds nothing; strip "- 2008 Remaster"; **a miss is checked again after a day, doubling up to 32 days** (`check_again`) | Its Typesense index over a full MusicBrainz copy (we ask the web service, one text at a time, and cache); absolute edit counts alone (lenient for short titles: "Help"/"Hurt" is 3 edits), so we add a normalised similarity threshold |
| **Alistral** `listens unlinked` / `listens wrong-mapping` ([unlinked.rs](https://github.com/RustyNova016/Alistral/blob/master/alistral_cli/src/tools/listens/unlinked.rs), [wrong_mapping](https://github.com/RustyNova016/Alistral/blob/master/alistral_cli/src/tools/listens/wrong_mapping/mod.rs)) | MIT | `unlinked`: unmapped listens **grouped by MSID** with counts, sortable by count/name/oldest; `wrong-mapping`: compare "artist title" of the submission with the mapped recording's (Sørensen–Dice, lowercase) and flag anything below 1, with a **whitelist** of confirmed mappings. Our "suspicious" report and "confirm = manual link" are these two | Strict "score ≠ 1 is wrong" (every "feat." credit would be listed): we use the matcher's score and a threshold |
| **Picard** ([`matching.py`](https://github.com/metabrainz/picard/blob/master/picard/matching.py), [`metadata.py`](https://github.com/metabrainz/picard/blob/master/picard/metadata.py)) | GPL-2.0-or-later | Weighted similarity over fields, **skipping a field missing on either side** (title 22, artist 6, length 8, album 12 …); `length_score = 1 − min(diff, 30 s)/30 s`; its `track_matching_threshold` default is 0.4 | Its release/medium/catalogue factors (a scrobble has no medium or label) |
| **beets** ([`config_default.yaml`](https://github.com/beetbox/beets/blob/master/beets/config_default.yaml)) | MIT | Track distance weights (title 3, artist 2, length 2), **length grace 10 s, max 30 s**; a "strong recommendation" needs a distance ≤ 0.04 | Album-level distance (we match single tracks) |
| **Koito** ([`internal/mbz`](https://github.com/gabehf/Koito/tree/main/internal/mbz), [`associate_track.go`](https://github.com/gabehf/Koito/blob/main/internal/catalog/associate_track.go)) | MIT | MusicBrainz behind an interface with a mock for tests; a request queue at a configured rate; a configured User-Agent; MBID first, then exact title + artist + release | Koito only *looks up* MBIDs it was given; it doesn't search |
| **musicbrainz_rs** ([crates.io](https://crates.io/crates/musicbrainz_rs), 0.15.0, 2026-11-30, maintained by Alistral's author) | MIT | The JSON shapes (checked against its types and MusicBrainz's docs) | **The dependency:** it brings its own HTTP stack (`api_bindium`) and global client settings, where every chorus provider shares one reqwest stack, one error classification (`ProviderError` → `RetryClass`) and per-instance base URLs (tests point at a local mock). Three read-only calls are ~150 lines; written ourselves |
| **MusicBrainz web service rules** ([rate limiting](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting), [search](https://musicbrainz.org/doc/MusicBrainz_API/Search)) | — | ≈ **1 request/second per IP**, beyond that **503**; the User-Agent must let them contact the maintainer: `Application/<version> ( contact-url or e-mail )`; Lucene `query` with `fmt=json`, `limit` ≤ 100; recordings carry `artist-credit` (name + `joinphrase`), `length` (ms), `releases`, `isrcs` | — |
| **strsim** ([crates.io](https://crates.io/crates/strsim), 0.11, already in the tree via clap) | MIT | Levenshtein distance and normalised similarity | — |

**Why written ourselves:** no crate does "score a scrobble against a recording"; the rules above are short, and must produce our `Confidence` and `Why`.

### The scoring function (`chorus_domain::matching`, pure, unit-tested)
- **Folding:** `normalise` (NFKC, lowercase, punctuation as separators) plus accents dropped (NFD without combining marks), so "Beyonce" = "Beyoncé".
- **Classes** (ListenBrainz's): `exact` (artist and title equal after folding), `high` (each ≤ 2 edits), `medium` (each ≤ 5), `low` (only after detuning either side). Detuned similarity counts 0.9.
- **Weighted score** 0..1: title 0.45, artist 0.30, length 0.15, release 0.10, each a normalised Levenshtein similarity (the best over the recording's title aliases; the release the best over its releases); a component missing on either side is left out and the weights renormalised.
- **Length:** within **3 s** is 1.0, then linear to 0 at 33 s; more than **30 s** apart **vetoes** the match (a live or extended version), whatever the names say.
- **Accepted** when the score is ≥ **0.85** *and* the class is `medium` or better, or `low` with **both lengths known and within 3 s** (a remaster or "feat." spelling is trusted only when the length confirms it), or `low` with an equal title and **an album both name** (the scrobbler sent the first of three artists).
- **Another take:** a concert against a studio recording, or lengths more than 30 s apart. A MusicBrainz album named by its evening ("2012-08-24: Reading Festival …") is a concert. A submitted MBID still says which song it is then, but the text isn't linked to the library's recording by it.
- **Why** is a sentence the UI shows: "title exact without decorations, artist exact, length within 3 s, release matches".

**Checked on a real history (G-081, 2026-12-22):** 13,221 texts of 106,440 listens, on a scratch copy.
- Of 4,132 linked texts whose lengths are both known, 95.5 % are within 3 s, 98.9 % within 30 s; what lies beyond are other versions and scrobblers that sent the time until the next song. The 3, 10 and 30 s limits stay.
- The 260 matches that came from a search alone score 0.877 or more, and all are the right song: 0.85 lets nothing wrong in. What was wrong was the take: studio listens matched to concert recordings whose albums are named by date (now told apart).
- Of 50 texts without a match, those looked up again are game music and videos MusicBrainz doesn't have, but for one whose credit was cut short on the same album (now accepted).
- The submitted MBIDs that score below 0.85 are mostly right too (an artist's name in another script, a composer for an orchestra), so their floor stays 0.6.
- "Suspicious" stays below 0.9: the Links page is where the rest is looked at, among it a fan upload of a cover that names the original artist, which no rule here can tell from an upload of the original.

### The step (`chorus_services::scrobble::musicbrainz`)
For an unlinked text (not kept unlinked by a person):
1. a submitted **recording MBID** not in the library: look it up (MusicBrainz follows merges, so a stale MBID becomes the current one); trusted unless MusicBrainz's names for it score below 0.6 against the text (a client that sent the wrong MBID);
2. a submitted **ISRC**: the recordings MusicBrainz has with it, scored;
3. **search** `recording:"<title>" AND artist:"<artist>"` (10 hits, quoted phrases with `\` and `"` escaped), scored; nothing accepted → search again **detuned**.
The accepted hits, best first (ties keep MusicBrainz's relevance order); hits within 0.02 of the best are treated as one song (MusicBrainz has duplicates), and the first the library has wins. **Library link** from a hit: its MBID in the library → one of its ISRCs on exactly one library recording → MusicBrainz's own artist and title through the library-text step. The link is `musicbrainz` with confidence `score × 0.9` and a Why naming the route ("MusicBrainz “Archangel” by Burial: its ISRC GBAYE0601498 is on one library recording; title exact without decorations, …").

### The cache (`mb_lookup`, migration 0005)
One row per **text key** (not per user: MusicBrainz's answer is the same for everyone). `matched` keeps the accepted recording as JSON, so after a scan the library is matched against it **locally**, without asking again. `no_match` is asked again after a day, doubling per miss up to 32 days (ListenBrainz's backoff). **Failures are never cached** (network, 503 after retries, unreadable answers): tuna's lesson, an error is not an answer. A query MusicBrainz refuses (400) counts as a miss, so it isn't asked every pass.

### Running it
- **On by default** (owner, question 17; built session 012). `--musicbrainz false` (env `CHORUS_MUSICBRAINZ=false`) turns it off, a bare `--musicbrainz` still means on; `--musicbrainz-url` (a mirror, or a test's mock), `--musicbrainz-contact <url>` (the User-Agent's contact), `--musicbrainz-interval-ms` (≥ 1000 for musicbrainz.org whatever is given), `--musicbrainz-sweep-secs` (600).
- **Texts that came with a recording MBID are asked about together,** 50 ids per request and up to 500 a pass; one that is missing (merged away) is looked up by itself. A MusicBrainz that answers 503 to every retry is left alone for two minutes, then the sweep goes on.
- **At the stream providers** MusicBrainz's own names are tried after the text's, and an answer while a provider was silent is asked again a day later, not after two weeks.
- **`chorusd serve --musicbrainz`:** a background task sweeps at start, every 10 minutes, and when `POST /api/listens/resolve` wakes it. Per pass and user: every cached match is checked locally, then at most 100 texts are asked about, the most listened first; a pass that was full is followed by the next at once, until nothing waits (2026-12-15). Never on the request path: a scrobble is stored and answered at once. Stops with the server; a lookup cut off is simply asked again.
- **`chorusd listens resolve --musicbrainz [--max-lookups 100]`:** the same for one user, in the foreground, with a report.
- **The client** (`chorus-providers::musicbrainz`): one request at a time, at least the interval apart (a gate shared by every caller); a 503 is retried after `Retry-After` or a doubling wait, 3 times, then transient; a `Retry-After` over **60 s** (`MAX_INLINE_WAIT`) is not waited out inside the call: the client answers `RateLimited`, logs a warning, and refuses further lookups locally (no request) until then, **clamped to 1 h** (`MAX_RETRY_AFTER`; a 429's `Retry-After` is clamped the same way), so the sweep stops its pass instead of holding the gate; answers are capped at 16 MiB (SINKS-IMPORTS.md §Bounded answers); 404 means "none"; 400 permanent; 3xx is a configuration error; redirects are never followed (the shared client's rule). User-Agent `chorus/<version> ( <contact> )`, without one the project's public address (owner, 2026-12-13; one place: `chorus-providers::http::with_contact`, also used for ListenBrainz, which blocks clients without a contact, and LRCLIB): chorus never puts personal data in it.
- **Tests never reach musicbrainz.org:** unit tests of the scoring, the client against a local mock (`tests/musicbrainz_client.rs`: query shape, User-Agent, 1-per-interval spacing under concurrent callers, 503 retry, classification), the step against a scripted fake (`scrobble/links_tests.rs`), and the real `chorusd serve --musicbrainz` against a mock in the e2e test.

## Link management

_Added in session 004 (M2, overnight): Alistral's `unlinked` and `wrong-mapping` tools as use cases (`chorus_services::scrobble::links`), the native API and `chorusd listens`. The web page comes with M6._

| Use case | API (scope `scrobble`) | CLI | Does |
|---|---|---|---|
| Unlinked texts | `GET /api/listens/unlinked?limit&offset` | `chorusd listens unlinked [--user] [--limit] [--offset]` | Keys with no link, **most listened first**, newest text, listen count, first/last time, `kept_unlinked`, and MusicBrainz's cached answer (matched-but-not-in-library, or no match + when it asks again) |
| Possibly wrong links | `GET /api/listens/suspicious?below=0.9&limit` | `chorusd listens suspicious [--below 0.9]` | Every **automatic** link, its text scored against the recording it points at (`matching::score`); listed if the score is below `below` or the matcher wouldn't accept it; worst first, then most listened |
| Link by hand | `PUT /api/listens/links/{key}` `{"recording": id}` | `chorusd listens link <key> <id \| mbid:<MBID>>` | Method `manual`, confidence 1, Why "linked by <user> to “…”"; **never replaced by the resolver**; every listen with the key follows; lifts a "keep unlinked". Linking a suspicious key to the recording it already has **confirms** it (Alistral's whitelist): manual links aren't reviewed |
| Unlink | `DELETE /api/listens/links/{key}?keep=true` | `chorusd listens unlink <key> [--let-resolver]` | Removes the link. **`keep` (the default)** records the key in `listen_link_block`: no automatic method (MBID, ISRC, text, MusicBrainz) links it again until a person does, so the wrong link doesn't come back on the next sweep. A play of our own track (`library`) still links: it *is* that track |
| Resolve now | `POST /api/listens/resolve` | `chorusd listens resolve [--musicbrainz]` | The library resolver over the user's unlinked keys and likes; wakes the MusicBrainz sweep when the server runs one (`{"linked", "musicbrainz"}`) |

`GET /api/listens` now carries each listen's `key`, so a client can go from a listen to its link.

**What follows a person's decision:**
- **Listens:** each listen with the key is logged `Change::Listen` (upsert), so clients re-read its recording through `/api/sync` (also on unlink: recording `null`).
- **Likes** made by that text (an unlinked like that followed the old link, `liked.messy_key = key`): they move to the new recording (`Change::Like` delete for the old, upsert for the new; if the user already likes the new one, the newer like wins), or become unlinked again on unlink.
- **ListenBrainz feedback:** moving a like withdraws the feedback on the old recording's MBID (score 0) and sends it for the new one. Last.fm loves are by text, which didn't change: nothing to send.
- **Listens already forwarded are not re-sent:** ListenBrainz and Last.fm received the text, and ListenBrainz maps it itself; correcting their mapping is ListenBrainz's own "link listen" tool.

### Likes linked after the fact (the gap in "Likes and deletes", filled) [G-046]
A like stored before chorus knew the track (a Last.fm love from Pano, an LB feedback by an MSID) went to ListenBrainz without an MBID and **failed** there ("the like stays in chorus"). When such a like is linked later (by a scan, the resolver, MusicBrainz or a person) to a recording **with an MBID different from what the like had**, a ListenBrainz feedback job by that MBID is queued (`WriteTx::link_like` → `tell_lb_about_linked_like`), if the user forwards to ListenBrainz. **A song not owned** [G-082]: MusicBrainz's answer about the text (`mb_lookup`) gives the love its MBID, at once when it is known, or as soon as it is (`tell_lb_about_match`, only for loves ListenBrainz could not be told about; those kept here on purpose stay here). What one plays and doesn't own is `GET /api/listens/songs?owned=false`, and a list in Statistics. Last.fm got the love by text at the time; nothing changes there. The link itself is logged (`Change::Like` upsert), so clients sync it.

## Ingress

All of it ends in `chorus_services::scrobble::Scrobbles`; one instance is shared by every adapter, so "now playing" is the same wherever it was reported.

| Endpoint | Crate | Credentials | Does |
|---|---|---|---|
| `POST /1/submit-listens` (`/1/submit-listens/` too) | chorus-lb | `Authorization: Token <device key>` with scope `scrobble` | `single`/`import` → External listens (one transaction; one bad listen refuses the batch); `playing_now` → now playing (`?return_msid=true` gives the key as a UUID-shaped `recording_msid`) |
| `GET /1/validate-token` | chorus-lb | header, or `?token=` | `{"code":200,"message":"Token valid.","valid":true,"user_name":…}`; a bad or scope-less key: 200 with `valid:false`; none: 400 |
| `GET /1/user/{u}/listens?count&min_ts&max_ts` | chorus-lb | a key **of that user** (LB: public) | newest first, exclusive bounds, not both, `count` ≤ 1,000 (default 25); multi-scrobbler reads it to spot duplicates |
| `GET /1/user/{u}/playing-now` | chorus-lb | a key of that user (LB: public) | `payload{count, user_id, playing_now:true, listens}` |
| `POST /2.0/` (`GET` too) | chorus-lb | `auth.getMobileSession(username, password = device key)` → session key = that key | `track.scrobble` (≤ 50, `artist[i]`…; ignored codes 1/2/3/4 per item (3: before 2002, 4: over a day ahead); duplicates count as accepted), `track.updateNowPlaying`; XML unless `format=json`; errors `{"error":code,"message"}` with 403/400/500 |
| `GET /rest/scrobble?id&time&submission` | chorus-subsonic | the app's own Subsonic credentials, scope `scrobble` | `submission=true` (default): an External listen of our track, linked at once, stamped `time` (ms; before 2002 or over a day ahead: error 0, nothing stored) or, without it, one track length before now; `submission=false`: now playing only |
| `POST /api/plays` | chorus-api (OpenAPI tag `scrobbles`) | `Bearer <device key>`, scope `scrobble`; **a device, not a browser session** | raw `PlayEvent`s of one or many plays (≤ 10,000 events; an event `at` before 2002 or over a day ahead refuses the request, 400); answers per play: `heard_ms`, `ended`, `listens_total`, `new_listens`, `new_events` |
| `GET /api/listens?before&limit` | chorus-api | scope `scrobble` (session or device) | the user's listens, newest first, with origin and linked recording |

**Leniency** (clients differ, and a lost scrobble is worse than an odd one): LB numbers may be strings, the body is read whatever its `Content-Type`, an unparseable MBID or ISRC in `additional_info` is dropped instead of refusing the listen, `Token` and `Bearer` are both accepted. **Strictness:** LB's limits (1,000 listens, 10,240 bytes per listen, `listened_at ≥ 1033430400`) and anything more than a day in the future are refused with LB's messages. The same time rule (`chorus_domain::listen::check_listen_time`) guards every ingress: Last.fm 2.0, Subsonic `scrobble` and `/api/plays` too.
**Not built:** Audioscrobbler 1.2 (no client of the owner's needs it; see Prior art), Last.fm's browser auth flow (`auth.getToken`/`getSession`) as ingress, LB's `listen-count`. Likes and deletes: see "Likes and deletes". [G-047]

## Pointing the apps at chorus

First create one key per app: `chorusd --db chorus.db device add --name "Pano Scrobbler" --kind scrobbler` (it prints the key once; `--kind scrobbler` gives only the `scrobble` scope).

- **Pano Scrobbler** (Android): in its accounts, add a custom ListenBrainz(-compatible) server. API URL: `https://<chorus>/` (Pano appends `1/…`). Token: the key. Remove the direct Last.fm/ListenBrainz accounts from Pano, or every play reaches the services twice (chorus forwards them).
- **Web Scrobbler** (browser): in its ListenBrainz account options, set the custom API URL to `https://<chorus>/1/submit-listens` (it wants the full URL) and the key as the user token.
- **multi-scrobbler**: a ListenBrainz *client* with `url: https://<chorus>/`, `token: <key>`, `username: <your chorus user name>`. It reads `/1/user/<name>/listens` to avoid duplicates, which needs that name.
- **Symfonium / Feishin / other Subsonic apps**: nothing to set up; turn on scrobbling to the server in the app's settings. Their own Subsonic device key already carries `scrobble`. Turn off any direct Last.fm/ListenBrainz scrobbling in the app.
- **Last.fm-only clients** (GNU FM / "Last.fm-compatible" option): API URL `https://<chorus>/2.0/`, username = your chorus user, password = the key.
- **Behind the Authelia gate** (`oidc-gated` on homeserver): these apps can't log in to Authelia; they come in over WireGuard or homeserver's `apiBypass`, exactly like the Subsonic apps (AUTH.md §Deployment modes). chorus still requires the key.

Menu names were not checked against the apps; the URL shapes were (Web Scrobbler's source; Pano setups documented by Tapedeck, Maloja and Koito). Revoke a key with `chorusd device revoke <id>` (ids from `chorusd device list`).

## Sink accounts and forwarding

_Added in session 004 (M2 wiring)._ The outbox above says *what* to deliver; this is *whose account* it goes to and *when*.

### Prior art (surveyed 2026-12-08)
| Project | How it keeps a user's LB token / Last.fm session key | Taken | Avoided |
|---|---|---|---|
| **Navidrome** (GPL-3.0; `core/agents/session_keys.go`, `adapters/lastfm/agent.go`, read at the source) | A `user_props` row per user and key (`LastFMSessionKey`, `ListenBrainzSessionKey`), **plain text**; Last.fm web auth through a callback page. On lfm error 9 it deletes the key in an `IMMEDIATE` transaction **only if it is still the key that failed**, so a re-link in between survives | The compare-before-disable rule (as a *generation* number), the per-user account model, web auth | Plain-text storage: a copy of the database would hand out both tokens |
| **multi-scrobbler** (MIT; docs + `LastfmApiClient.ts`) | Config file for the LB token; the Last.fm session written to a JSON credentials file in its config folder after the web-auth callback | Web auth; its notes: since **2026-12-01 free Last.fm API keys can scrobble and send now playing but not read history**, and Last.fm refuses scrobbles older than ~2 weeks | Files beside the config (chorus has one database and one key file to back up) |
| **Koito** (MIT) | Receives scrobbles; not a forwarder of user credentials, nothing to take here | — | — |
| **chorus app passwords** (AUTH.md) | Derived from `server.key`, nothing stored | The principle: the database alone reveals nothing | — |

**Why sealed in the database** (default; open question 7): the credential must be *usable* by the server, so it can't be hashed; sealing it under a key derived from `server.key` keeps the "DB leak alone reveals nothing" property the app passwords have, while a backup stays one database plus one key file. The AEAD is RustCrypto's `chacha20poly1305` (XChaCha20-Poly1305: random 192-bit nonces never collide in practice); writing our own crypto was never an option.

### Model (`scrobble_account` in `0001_schema.sql`, chorus-store `sink.rs`; [REFACTOR-scrobble-accounts.md](../history/REFACTOR-scrobble-accounts.md))
- One row per account: `uuid`, `user_id`, `protocol` (`listenbrainz` | `lastfm`), `base_url` (the server; unique per user and protocol), `enabled` (the **switch**: on = listens are queued and claimed), `account_name` (the name at the service, for display), `sealed` (the credential), `generation` (bumped on every new credential), `state` (`active` | `needs_auth`), `last_error` class + text + time, `last_ok_at`.
- **Sealing** (chorus-auth `seal.rs`): key = HMAC-SHA256(server key, "seal" ‖ "sink-credentials-v1") (the same length-prefixed derivation as app passwords, with its own label); stored as `0x01 ‖ nonce(24) ‖ ciphertext+tag`; the AAD names the purpose, user, protocol and address, so a sealed value copied to another account does not open. A wrong `server.key` gives "can't be opened", handled as revoked (below).

### The adapter (`chorus-server` `sinks.rs`)
`AccountSink` implements the core's per-protocol `ScrobbleSink`. Per account it loads the row, opens the credential and keeps one provider client per (account, generation), built at the account's own address (a Last.fm-protocol client gets `<base_url>/`, since a redirect from `/2.0` would turn its POST into a GET; a non-Last.fm server's approval page is `<origin>/api/auth/`): the LB client remembers its rate-limit window, and a credential changed from the CLI takes effect on the next pass without a restart.
- **Auth** (LB 401/403, lfm 4/9/…, a credential that can't be opened): the account is marked `needs_auth` *for the generation that failed only*; the deliveries become `held`. Every later delivery for that account is held **without a request**, and now playing is not sent: a revoked token never spins.
- **The API account refused** (lfm 10, 13, 26): not the person's to fix. No account is marked; Last.fm deliveries pause and the administrators are alerted (question 21).
- Other failures are recorded on the account (`last_error`) for the UI; the outbox retries them (transient, rate limit) or fails the listen (permanent).
- Setting a new credential or `chorusd sink enable` makes the account active and **releases** the held deliveries.

### Scheduling (`chorusd serve`)
- **Outbox task:** one pass per sink at start, then every `--outbox-interval-secs` (default 30, the first backoff step) **or at once when a forwarded listen is stored** (`Scrobbles::outbox_wake`, a `Notify`). Stops on SIGTERM/Ctrl-C with the server; a request cut off mid-way is retried after its lease.
- **Now playing:** `Scrobbles::set_now_playing` hands a *new* track (not every report of the same play) to a channel of 64; a task sends it to each active account, 15 s at most, failures logged and dropped (never queued, as Last.fm asks). A full channel drops reports.
- **The Last.fm API account**: forwarding to Last.fm runs only with the installation's own API account; without it, Last.fm deliveries wait. An administrator enters it in Settings (`PUT /api/admin/lastfm`): it is checked with Last.fm, sealed under the server key (`server_secret`) and used at once, with no restart. The start flags (`--lastfm-api-key`, `--lastfm-secret-file`) win over it, and while they are given it can't be changed from Settings.
- **Relinking:** after each finished scan (see Linking).

### Commands
| Command | Does |
|---|---|
| `chorusd sink lb set <user> [--url U] [--backfill-since YYYY-MM-DD] [--token-stdin]` | Checks the token with `validate-token` at `--url` (default `--lb-url`), then seals and stores it with the server's user name; switch on; held deliveries released; past listens queued from the date |
| `chorusd sink lastfm link <user> [--url U] [--backfill-since YYYY-MM-DD] [--poll-secs 5] [--timeout-secs 900]` | Last.fm-protocol web auth (Last.fm, or Libre.fm with `--url`): `auth.getToken`, prints the approval URL, polls `auth.getSession` (lfm 14 = not yet), stores the session key sealed. Needs `--lastfm-api-key` + `--lastfm-secret-file` |
| `chorusd sink list` | Every account: protocol, address, switch, state, deliveries sent/pending/held/failed, last error |
| `chorusd sink disable / enable / remove / retry <user> <lb\|listenbrainz\|lastfm> [--url U]` | Switch off (queued listens wait); on again (+ clears needs_auth, releases held); forget the account (credential and queue deleted); make every waiting delivery due now |
| `chorusd import <listenbrainz\|lastfm\|maloja\|spotify> <user> <path>…` | A history file (a Spotify download folder is read whole) through the parsers of SINKS-IMPORTS.md into `Imported` listens; per-file report; forwarded only with `--forward`; idempotent |

The default service URLs are flags (`--lb-url`, `--lastfm-url`, `--lastfm-auth-url`, also as `CHORUS_*` env); each account then carries its own address. The same operations are `/api/sinks` (design/API-ADMIN.md), accounts named by uuid.

### Imports
- The parser runs on a blocking thread and feeds a bounded channel (2,000 rows); listens are stored in transactions of 500 through `Scrobbles::submit`, which resolves and dedups them.
- **Idempotent:** a re-imported row has the same text and time, so `same_listen` returns the stored listen. Overlapping exports, or a history that overlaps live scrobbles, dedup the same way. A file that breaks half-way keeps what was stored before the error; running it again finishes it.
- **Spotify** (`judge_imported`): a row that links to a library recording of known length passes the listen rule against it ("next" after 3 of 4 minutes counts); any other row counts from 30 s, as Spotify counts a stream (question 10). A song that joins the library later keeps the listens it was imported with; `played` is not stored with them. Rows under 15 s are skipped by the parser.

## Likes and deletes

_Added in session 004 (M2, agent D). PLAN §2: "Edits and deletes: sent to LB through `delete-listen`; Last.fm has no delete API, so the edit is recorded as local-only and you are told. Loved tracks: feedback is mirrored as LB feedback and Last.fm `track.love`."_

### Prior art (surveyed 2026-12-08)
| What | Licence | Taken | Avoided, and why |
|---|---|---|---|
| **ListenBrainz feedback** ([recordings API](https://listenbrainz.readthedocs.io/en/latest/users/api/recordings.html), [feedback JSON](https://listenbrainz.readthedocs.io/en/latest/users/feedback-json.html)) | GPL-2.0-or-later (server), docs read | The contract: `score` **1 love, -1 hate, 0 remove**, one feedback per request, by `recording_mbid` *or* `recording_msid`; `get-feedback` with `score`/`count`/`offset` answering `{feedback[{created, recording_mbid, recording_msid, score, user_id}], count, offset, total_count}`. Reimplemented as ingress, and called as a client | — |
| **ListenBrainz `delete-listen`** ([core API](https://listenbrainz.readthedocs.io/en/latest/users/api/core.html)) | same | It takes `listened_at` (seconds) + `recording_msid`; deletion is deferred ("shortly after the hour"). The **submit answer carries no MSID** (only `playing_now` with `return_msid=true` does), but every listen read back from `GET /1/user/{u}/listens` has its `recording_msid` ([JSON docs](https://listenbrainz.readthedocs.io/en/latest/users/json.html)) | Storing LB's MSID at submit time: impossible, LB doesn't return it. Calling `playing_now?return_msid` to learn it: it would change the user's "now playing" on LB as a side effect |
| **Navidrome** (GPL-3.0; docs) | — | Its UI heart *is* the Subsonic star (one stored flag per user and item), and it does **not** mirror stars to Last.fm or ListenBrainz: people use NaviSync for that. Confirms star = love for songs | Leaving loves unmirrored: PLAN §2 wants them mirrored |
| **NaviSync** ([README](https://github.com/zeroquinc/NaviSync)) | MIT | The need itself (Last.fm hearts ↔ Navidrome stars, push direction opt-in) | Its fuzzy artist/title matching with thresholds and prompts: chorus forwards what the like is about (MBID for LB, the text for Last.fm) and links by the resolver's explainable rules |
| **Koito, Maloja, multi-scrobbler** | MIT / GPL-3.0 / MIT | Nothing: none of them stores or relays loves or deletes (checked their docs and READMEs; multi-scrobbler relays scrobbles only) | — |
| **Owner's projects** (tuna, coldstore) | ours | Nothing to take: neither had loves; tuna's lesson (classify transient errors, never cache them as answers) is already in `Delivery` | — |

**Why written here:** the rules are short and sit on the core's types (`MessyKey`, `Delivery`, the change log); the HTTP calls already existed in `chorus-providers`.

### Model (`chorus_domain::like`, migration `0004_likes.sql`)
- **`Feeling` = love | hate; no feeling = no row.** `Option<Feeling>` everywhere a like can be cleared, so "neutral" can't linger as a third stored state. LB's score maps one to one; Last.fm only knows love, so hate and none both mean "not loved" there (`track.unlove`); Subsonic's star is love.
- **Keyed by recording, with the text always kept (one table, `liked`).** Decided: a like is about a **library recording** when chorus knows it (that is what clients show and sync: `Change::Like{recording}`), else about **what the client named**: its text (a Last.fm love of a track heard elsewhere, or an LB feedback by an MSID chorus gave out) or a bare recording MBID (LB feedback by MBID). Why not key everything by `MessyKey` like listens: a Subsonic star names a recording, which has no single text key (title aliases, several releases), and clients need the recording. Why not recordings only: the hub must forward a love from Pano for a track not in the library, and must not drop it. Why one table with the text kept even for recording likes: `recording_id` is `ON DELETE SET NULL`, so a rescan that drops the recording turns the like into an unlinked one with its text, which links again later, instead of the like vanishing (user data is never rebuilt by a rescan).
- **Uniqueness** (one like per user and recording, or per text key / MBID while unlinked) is kept by the store in the write transaction, not by UNIQUE indexes: a rescan's SET NULL could make two rows collide, and a constraint failing inside the scanner's delete would stop the scan.
- **Linking unlinked likes:** when a listen's key is linked (`link_key`), likes with that key follow; after each scan `link_unlinked_all` also links likes by MBID, by their text's listen link, or by the resolver. If the user already likes that recording, the newer like wins.
- **Liking a recording folds in** an earlier unlinked like of the same text (same wish, same thing).
- **Album and artist stars** (Subsonic `albumId`/`artistId`) are kept in `album_star` / `artist_star` with `Change::AlbumStar` / `ArtistStar`. Not forwarded: neither service has album or artist loves. Kept by id (open question 13).
- **Change log:** `Like` (upsert/delete) for recording likes only (an unlinked like has nothing a client could show), scope `playlists`, private to the user.

### Egress: typed jobs in the outbox (`chorus_domain::outbox::Job`, table `sink_job`)
- **`Job::Feedback { feeling, recording_mbid, artist, title }`** and **`Job::DeleteListen { listened_at, artist, title, acked_at }`**, frozen as JSON when queued, so a job never depends on rows that change or vanish (the deleted listen, a rescanned recording).
- **Same machine as listens:** `Delivery::after` (pending → sent | failed | held, backoff, rate limits), the same lease (5 min), the same pass (`deliver_due` runs the sink's due jobs after its listens), the same `AccountSink` (an Auth refusal marks the account `needs_auth` for its generation and holds; `sink enable`/new credentials release held jobs; `sink retry` makes them due). **A `sent` job is final** and never sent again; a new wish is a new job.
- **Why a second table, not more rows in `outbox`:** `outbox` is keyed by (listen, sink) with a cascading foreign key to the listen, and migration 0002 is permanent. A delete job must outlive its listen. So the *kind* is a typed enum on one state machine and one worker, stored beside the listen outbox.
- **Coalescing:** while a job is pending or held, a newer wish about the same subject (`recording:12`, `text:<key>`, `mbid:<uuid>`, `listen:40`) replaces its body and bumps its `version`: love, unlove, love while ListenBrainz is down is one request. The worker settles only the version it sent; a body changed while the request was in flight stays pending, due at once, and goes next.
- **Which sinks:** feedback goes to every sink the user has switched on; a delete only to sinks that **acknowledged** that listen (`sink_ack`) and can delete (`Sink::supports`: Last.fm can't, and the schema refuses such a row). A listen not yet sent anywhere just disappears with its deliveries.
- **Setting the same feeling again queues nothing** (Symfonium re-stars favourites when it syncs).

| Job | ListenBrainz | Last.fm |
|---|---|---|
| Feedback love / hate / none | `recording-feedback` with `recording_mbid` and score 1 / -1 / 0. **No MBID → failed** "the like stays in chorus" (below) | `track.love` / `track.unlove` / `track.unlove` by artist + title; no text (bare MBID) → failed |
| Delete listen | read back `GET /1/user/<account name>/listens?max_ts=<at+1>&count=100`, find the listen at that second with the same artist and title (normalised), then `delete-listen` with its `recording_msid`. Not found: **transient for a day after our acknowledgement** (LB stores listens asynchronously), then failed "deleted already" (`delete_lookup_miss`) | never queued; the API answers `kept_at: ["lastfm"]` |

**LB without an MBID (SINKS-IMPORTS open question 2), conservative choice:** a like of a track without a recording MBID is not sent to ListenBrainz (the job fails with the reason; the like stays in chorus and still goes to Last.fm). LB's MSID for that text is only knowable for a listen chorus forwarded (by reading it back, as deletes do); guessing a recording would love the wrong one. Open question 12 asks whether to love by the MSID of the newest forwarded listen of that text instead. **Since session 004 (overnight):** once such a like is linked to a library recording with an MBID, ListenBrainz gets it by that MBID (§"Likes linked after the fact").

### Deletes
- `DELETE /api/listens/{id}` and LB `/1/delete-listen` delete the listen **here at once** (`Change::Listen` delete), queue the LB delete in the same transaction, and answer which services keep it. The play and its events stay (so re-judging the play never re-creates the listen).
- **Deleted while in flight:** a listen deleted while its request is on the wire has no acknowledgement yet, so the deletion queues nothing. When the service then accepts it, `settle_batch` finds the delivery gone and queues the delete itself (`WriteTx::delete_late_arrival`). Still open: a crash between the request and its answer, where nobody learns that it arrived. [G-048]
- **Resubmitted after a delete:** a client sending a deleted listen again (an offline queue flushing late) is ignored: the deletion leaves a tombstone (question 15). [G-049]

### Ingress
| Endpoint | Credentials | Does |
|---|---|---|
| Subsonic `star` / `unstar` (`id`, `albumId`, `artistId`, repeatable) | the app's key, scope **`playlists`** | songs → love / clear the love (a hate set elsewhere is not a star, so `unstar` leaves it: `after_unstar`); albums/artists → stars. Every id is checked before anything is written |
| Subsonic `getStarred2`, `getStarred`, `getAlbumList2?type=starred`; `starred` on every song/album/artist listed | scope `library` | Symfonium and Feishin read `starred` on each item and sync favourites with `getStarred2` |
| `POST /1/feedback/recording-feedback` | LB token = a scrobbler key (`scrobble`) | score 1/-1/0 (string scores accepted); `recording_mbid` (in the library or not), or a `recording_msid` chorus gave out (`playing_now?return_msid=true`, or a listen read back): its text from a stored listen or what is playing; an unknown MSID is a 400 asking for the MBID |
| `GET /1/feedback/user/{u}/get-feedback` | a key of that user | LB's shape; `score`, `count`, `offset` |
| `POST /1/delete-listen` | a key of that user | `listened_at` (s) + `recording_msid`; answers ok when there is no such listen (as LB, so a retried delete is harmless) |
| Last.fm 2.0 `track.love` / `track.unlove` | session key = the device key | a like of `artist` + `track`; unlove keeps a hate |
| `GET /api/likes`, `PUT /api/likes/{recording}` `{"feeling"}`, `DELETE /api/likes/{recording}` | scope `playlists` | answers `{recording, before, feeling, changed}` |
| `DELETE /api/listens/{id}` | scope `scrobble` | answers `{id, deleting_at, kept_at}` (`kept_at: ["lastfm"]` when Last.fm had it) |

Scrobbler keys may set likes through the LB and Last.fm APIs: that is what the love button in Pano does, and those keys carry only `scrobble`.

## Failure modes

| What happens | What chorus does |
|---|---|
| A client resends a batch (timeout, reconnect) | Play events: ignored by `(play, seq)`. Listens: `same_listen` returns the stored one; the client still gets `ok` |
| The same play from two apps (Pano + Symfonium) | One listen: same key, artist+title or linked recording, within 30 s, or within one track length across different sources |
| A client clock far off | Play events are ordered by `seq`, never by time; heard time is capped by the wall-clock gaps between events; listens (and play events) more than a day ahead are refused; older than 2002 too (LB's rule), at every ingress |
| A seek to the end of a track | Not heard: heard time counts position *advance* between events only up to the seek's `from` |
| A crashed player that never sends `ended` | The play counts up to its last event; nothing unreported is heard |
| ListenBrainz/Last.fm down for days | Deliveries stay pending with backoff (30 s → 6 h); nothing is lost or failed. Once a request fails as a whole in a pass (down, timeout, rate limit, auth), that user's other batches get the same answer unsent, so one pass makes one slow request per user, not one per 50 listens |
| A revoked LB token / Last.fm session | The account becomes `needs_auth` (shown by `chorusd sink list`); deliveries are `held` with no further requests; a new token (`sink lb set`, `sink lastfm link`) or `sink enable` releases them |
| A late "401" for a token already replaced | Ignored: the account is only marked for the generation that failed (Navidrome's compare-and-delete) |
| `server.key` lost or replaced | Sealed credentials can't be opened: treated as revoked; set them again |
| The database copied without `server.key` | The tokens in it are sealed: unreadable |
| A sink switched off with listens queued | They wait, pending, and go when it is switched on again |
| No Last.fm API account configured | Last.fm deliveries wait; ListenBrainz is unaffected |
| An import run twice, or overlapping exports | Every row is a duplicate the second time: nothing stored twice; with `forward`, nothing sent twice |
| A listen the service rejects as invalid | `failed`, with the reason kept for the UI |
| chorus crashes after the service accepted, before our commit | Sent again after the 5-minute lease; both services dedup an identical scrobble |
| A rescan removes a recording | Its links cascade away; listens keep their text and are linked again when it returns |
| A love, unlove and love again while ListenBrainz is down | One queued job whose body changed twice: one request when LB is back |
| The user unloves while the love is on the wire | The answer can't settle the newer wish (version check); it goes right after |
| A love for a track without a recording MBID | Sent to Last.fm; LB job failed with the reason; the like stays in chorus, and goes to LB by MBID once it is linked to a recording that has one (§Link management) |
| A track loved on Pano that the library doesn't have | Stored unlinked with its text, forwarded; linked when the track arrives (scan sweep) |
| A rescan drops a loved recording | The like keeps its text, becomes unlinked, and links again when the recording returns |
| A listen deleted that LB has | LB `delete-listen` after reading the listen's MSID back; LB not listing it yet: retried for a day, then failed |
| A listen deleted that Last.fm has | Local only; the API says `kept_at: ["lastfm"]` |
| Symfonium re-stars every favourite on sync | Unchanged feelings queue nothing and log nothing |
| A key without `scrobble` (Atlas) | LB: 401 / `valid:false`; Last.fm: error 4 or 9; native API: 403 |
| MusicBrainz lookups not approved (the default) | No request leaves; the library steps link what they can; texts stay unlinked and listed |
| MusicBrainz down, or answering 503 | Retried 3 times with `Retry-After`/doubling waits, then the pass stops; nothing cached; the next pass (10 min, or "resolve") continues |
| MusicBrainz asks to wait longer than a minute (`Retry-After`) | No sleeping inside the call: the pass stops, and lookups are refused locally until the time given, at most 1 h (a nonsense "wait a week" is clamped and logged) |
| MusicBrainz refuses a query (400) | Cached as a miss (asked again after the backoff), not every pass |
| MusicBrainz names the right song but the library doesn't have it | Cached as matched; linked locally after the scan that adds it, without asking again |
| A remaster/"feat." spelling with no length | Not linked by MusicBrainz (low class needs the length); listed as unlinked for a person |
| A live version 90 s longer than the studio recording | Vetoed by the length (> 30 s apart) |
| Two MusicBrainz duplicates of one song | Within 0.02: the first the library has wins; else the best is cached |
| A backlog bigger than one outbox pass (5,000) | The next pass starts at once instead of after the interval (10k listens: 0.7 s, was 30 s) |
| A client sent the wrong recording MBID | MusicBrainz's names for it score < 0.6 against the text: ignored, searched by text instead |
| A wrong automatic link | Listed by "suspicious"; unlink (kept unlinked) or link by hand; every listen and like follows, clients sync, ListenBrainz feedback moves |
| A person's link vs a later resolver pass | The resolver never replaces `manual` (`may_replace`), nor links a kept-unlinked key; the like sweep doesn't either (`link_like_found`) |

## Open questions for the owner

Conservative choices were made so work could continue; each is cheap to change.
1. ~~**`/1/user/{u}/listens` and `playing-now` need the user's own key**~~ **Answered (2026-12-09): private on chorus** (key required); public on ListenBrainz is LB's own setting. Was: (ListenBrainz makes them public). Keep private, or make "now playing" public for a profile page?
2. ~~**Subsonic `submission=false` records no play event**~~ **Answered: keep it as now-playing only.** Was: only "now playing" (as Navidrome). PLAN §2 listed it as a PlayEvent source, but a start without any later event adds a dangling play; skip detection for Subsonic apps can be derived from now-playing-without-listen later if wanted.
3. ~~**Imports are never forwarded**~~ **Answered (2026-12-09): forwarding is opt-in per import.** Built: `POST /api/imports?forward=true` and `chorusd import --forward` queue the import's listens for every enabled account except the service they came from (`WriteTx::forward_import`); the job keeps the choice, so a resumed one goes on the same way. Asking for it in a second import of the same file sends what the first one stored. The web page has no switch for it yet. Was: never forwarded to ListenBrainz/Last.fm. A Spotify history import might be one you *do* want on Last.fm. Per-import opt-in? [G-080]
4. ~~**Enabling a sink does not replay history.**~~ **Answered (session 009): adding an account offers an optional backfill from a date** (built: `backfill_since`). Was: Backfill on request (e.g. "send my last 2 weeks")? Last.fm refuses scrobbles older than ~2 weeks anyway.
5. ~~**Browser sessions can't post play events**~~ **Answered: one device per browser**, registered on its first play. Was:  (no device). The M6 web player should register a device per browser on first play; agree? [G-140]
6. ~~**Links are per user.**~~ **Answered (2026-12-09): mostly one user; share strong links** (MBID/ISRC) between users, text links stay per user. Was:  With one owner this changes nothing; for several users, should a link found by MBID/ISRC be shared? Not built: `listen_link` is keyed per user [G-139].
7. **Where LB tokens and Last.fm session keys live.** Chosen: in the database, sealed (XChaCha20-Poly1305) under a key derived from `server.key` (see "Sink accounts"). Alternative: one file per user and service in the secrets folder (as the OIDC client secret). Keep sealed-in-DB?
8. **A revoked token holds deliveries until the owner acts** (`chorusd sink lb set` / `sink enable`), with `chorusd sink list` as the only signal until the M6 settings page. Want an alert (the in-app alerts of PLAN §1) when an account needs new credentials? [G-033] **Answered (owner, 2026-12-11): yes: the server sends the alert to the clients, each shows it its own way. Built in session 013:** `GET /api/alerts` lists each switched-on account in `needs_auth` (`AlertDto::SinkNeedsCredentials`); every sink write that can change that records a private `alerts` change, so clients ask again (client-core `SyncView::alerts`); the TUI says a new alert once and lists them on Settings.
9. ~~**`chorusd sink remove` keeps the queued listens**~~ **Answered: removing an account drops its queue** (failed, reason "account removed"); the listens stay in chorus. Was:  (pending, never sent while there is no account). Should removing also drop them (fail them as "account removed")?
10. ~~**Spotify rows under 4 minutes of tracks not in the library are not imported**~~ **Answered (2026-12-09): ≥ 30 s counts** (Spotify's stream threshold) for tracks not in the library. Was:  (undecided). Alternatives: count them at Spotify's own 30 s "stream" threshold, or store them as "unverified" listens. Default: wait for the library (import again later). Built in 0.0.13 [G-137].
11. ~~**`/api/sinks`**~~ **Answered: build `/api/sinks` with the settings page** (the owner won't use the CLI day to day). Was:  (list/set/disable from the web UI) was not built; the CLI covers it until M6. Build it before the settings page, or with it? [G-050]

12. ~~**Loving on ListenBrainz without an MBID.**~~ **Answered (2026-12-09): store LB's MSID per listen and love by it when there is no MBID.** The owner: test the matching well. Built (`listen.lb_msid`; LB ingress keeps it). Was:  Today such a like is not sent to LB (job failed, reason kept). Alternative: love by the `recording_msid` of the newest listen of that text that LB acknowledged (read back as deletes do). Worth it, or wait for M4's MusicBrainz resolver to give more tracks an MBID? [G-051]
13. ~~**Album and artist stars are kept by id**~~ **Answered: keep names (and MBIDs when known) with album/artist stars** so they relink after a rescan. Superseded (schema audit): "hidden, never deleted while user data points at it" keeps a starred row alive through rescans. Was:  and lost if a rescan recreates the album/artist. Keep their names too (like likes), or accept it until the organiser (M5) makes ids stable? [G-052]
14. ~~**Hate on Last.fm**~~ **Answered: send `track.unlove`** (as today). Was:  is sent as `track.unlove` (Last.fm has no hate). Fine, or leave Last.fm untouched on hate?
15. ~~**Deleted listens have no tombstone:**~~ **Answered: keep tombstones** (key + time; resubmits ignored). Built (session 012): deleting a listen writes a `listen_tombstone` (user, time, text key and artist + title key); `insert_listen` answers `ListenInsert::Tombstoned` for a submission of the same text within 30 s of it (`chorus_domain::listen::buried`, narrower than dedup on purpose), and imports count it as "deleted before". Test: `a_deleted_listen_is_deleted_at_listenbrainz_only_if_it_had_it`. The API's import report carries the count too (`ImportFileReport.deleted_before`, session 012; test `chorus-server/tests/import.rs::the_api_report_counts_listens_deleted_before`). **How a client shows it** (owner, session 012): next to the duplicates, as "skipped: 12 already there, 3 deleted before", with a short explanation on hover or tap: "you had deleted these, so the import didn't bring them back". The web import page that shows it is not built yet ([G-131]); the TUI has no import screen. Was:  a client resubmitting one later stores it again. Keep a tombstone (key + time) so resubmits are ignored? [G-049]
16. ~~**Subsonic ratings**~~ **Answered: store the 1–5 rating and also map 5 → love, 1 → hate.** The rule is built (session 012: `Stars::feeling`, tested; 2–4 and clearing leave a feeling alone) **Changed by the owner (2026-12-11): the star rating wins over love/hate: 5★ = love, 1★ = hate, 2–4★ clears love/hate**; **built in session 013** [G-143]: `Stars::feeling_after_rating`, `Scrobbles::rate_recording` (one write transaction; the native `PUT /api/ratings/recording/…` and Subsonic `setRating` both call it; clearing the rating leaves the feeling; tests `chorus-api/tests/per_user.rs::a_songs_rating_wins_over_love_and_hate` and the Subsonic one below), and Subsonic `setRating` applies it to songs (session 012, after the services refactor): `Scrobbles::rate_track` sets the rating and the feeling in one write transaction, and a love or hate is forwarded like any like. Albums and artists keep only the rating (loves are per recording). Test: `chorus-subsonic/tests/http.rs::a_song_rated_5_is_loved_and_1_hated`. Was:  (`setRating`, 1–5) are not mapped. Map 5 → love and 1 → hate, or keep ratings separate (M9 radio could use them)? [G-053]
17. ~~**MusicBrainz lookups are off**~~ **Answered: on by default** (built session 012: `--musicbrainz false` turns it off; the e2e tests set it off and point the linking test at a mock). The owner also wants server settings in a file, not only flags (both allowed). Was:  (`--musicbrainz` to turn on). They send each unlinked listen's artist and title (and a submitted MBID or ISRC) to musicbrainz.org, one request a second, with a User-Agent naming chorus and its version. Approve turning them on for homeserver? And which **contact** goes into the User-Agent (MusicBrainz asks for one; chorus has no project URL yet, and adds nothing personal by itself): a public repository URL once there is one, the instance URL, or none? [G-054]
18. ~~**Matching thresholds**~~ **Answered and done (2026-12-22):** tuned on the real history, §"The scoring function". [G-081]
19. ~~**Links are per user, the MusicBrainz cache is global**~~ **Answered: global MusicBrainz cache is fine;** strong links shared (see 6). Was:  (MusicBrainz's answer about a text is the same for everyone). Fine for several users, or should a household keep separate caches?
20. ~~**A MusicBrainz match for a track not in the library**~~ **Answered: use it** for LB loves (MBID) and a "listened but not owned" want list feeding M5. Was:  is cached (MBID known) but not used further. It could give ListenBrainz loves of such tracks their MBID (open question 12), or feed the M5 acquire queue ("you listen to this a lot and don't own it"). Want either? [G-082]
21. ~~**A wrong Last.fm installation key marks everyone's account.**~~ **Answered: pause Last.fm server-wide and alert the admin** on errors 10/26; no account gets flagged. Built: errors 10, 26 and 13 (a signature made with the wrong shared secret, the same mistake) on a write are noted on the API account itself (`chorus_providers::lastfm::AppStanding`); Last.fm deliveries stop, untouched, one tries again each hour, a new API account is used at once, and administrators get `AlertDto::ApiAccountRefused`. While paused, accounts at other Last.fm-protocol servers wait too: they use the same API account. Was:  Last.fm errors 10 and 26 (invalid or suspended *API key*, the installation's, not the person's) are classified `Auth`, so every user's Last.fm account becomes `needs_auth` and each needs `chorusd sink enable` once the flag is fixed. Alternative: classify them as an installation fault (all Last.fm deliveries wait, no account touched). Worth it with one owner? [G-055]
22. ~~**Provider answers are read whole.**~~ **Resolved (session 004, night hardening):** every answer is read through `http::read_body`, capped per call kind (writes 1 MiB → transient, pages 4 MiB and MusicBrainz 16 MiB → permanent; error bodies cut at 64 KiB). SINKS-IMPORTS.md §Bounded answers. Was: LB, Last.fm and MusicBrainz bodies have no size cap (base URLs are admin flags, so only a misconfigured or hostile *configured* host could send gigabytes). Cap at e.g. 16 MiB, or trust the configured hosts?
23. ~~**MusicBrainz `Retry-After` is obeyed however long**~~ **Resolved (night hardening):** up to 60 s it is waited out in the call; longer, the client answers `RateLimited` and refuses lookups locally until then, clamped to 1 h and logged (§Running it). Was: (up to 3 times), holding the one-at-a-time gate and the sweep. Cap a wait at, say, 5 minutes and stop the pass instead?
24. ~~**Very large single items in history files**~~ **Resolved (night hardening):** items are capped at 4 MiB by a streaming scanner, a bigger one is skipped as `TooLarge` with its size, and one-page Last.fm files stream their tracks (SINKS-IMPORTS.md §Imports). Was: (one giant JSON object, a single-page Last.fm file) are parsed whole; lines are capped at 1 MiB, items are not. The files are the owner's own exports, so this was left. Cap items too?
25. ~~**Resolver cost per submission:**~~ **Resolved for imports (night hardening):** `resolve::FindCache` resolves each distinct text once per import (and once per request for an LB `import` batch), with the same answers (tested); 100k listens import in 108 s instead of 327 s (PERF.md). What remains per text is open question 27. Was: each new listen's text runs the library steps (indexed, with a `LIKE` prefilter) inside the submit; an authenticated LB `import` of 1,000 listens does it 1,000 times. Fine at one owner's scale (measured nothing slow), or defer linking of `import` batches to the background sweep?
26. ~~**`/api/plays` has no cap on events per play across requests**~~ **Resolved (night hardening):** `MAX_EVENTS_PER_PLAY` = 1,000, enforced in the store's transaction; a batch that would pass it is refused whole with 409. Was: (10,000 per request; `MAX_LISTENS_PER_PLAY` caps the *listens* one play makes at 20). A key with `scrobble` can grow `play_event` without bound, as any authenticated writer can. Cap events per play (e.g. 1,000)?
27. ~~**The library text step scans every title alias**~~ **Answered: build the normalised-title index**, tested on real data before/after. Built: `recording_alias.title_key` (`chorus_domain::matching::title_key`), written by the scanner, filled for older rows when the store opens, read by `Store::recordings_titled`. A title more than 2,000 recordings share is left unlinked. The before/after run on real data is still to do. Was:  (`LIKE '%word%'`, ~12 ms at 100k tracks for a rare word, which is any text the library lacks), keeps only the first 200 candidates, and folds ASCII case only (`LIKE`). An index of *normalised* titles (in memory per run, or a column kept by the scanner) would make it a lookup and would also find what the truncation and the case folding miss: more links, so a matching change, not just a speed-up. It is the main remaining cost of an import (108 s for 100k listens) and of each scrobble. Build it? [G-083]
28. ~~**A later listen's MBID doesn't upgrade an earlier text link of the same key.**~~ **Answered: upgrade text links when a later listen carries an MBID**, tested on real data. Built (session 012): `submit` resolves a linked text again when the new listen carries an MBID or ISRC whose link would replace the old one (`LinkMethod::upgradable_by`; `link_key`'s `may_replace` keeps manual links); test in `the_resolver_links_by_mbid_then_text_and_leaves_ambiguity_alone`. The real-data run is still to do. Was:  `submit` resolves only keys with no link yet, so once "Archangel" is linked by text, a later listen of the same text that carries the recording MBID keeps the weaker `library_text` link. The same listens in one batch end with the `mbid` link. Found by the FindCache equivalence test, and left as it was (the night's rule was "identical semantics"). Re-resolve keys whose new listen brings an MBID or ISRC the link didn't use? [G-084]

## Night hardening (session 004, 2026-12-09)

Open questions 22–26 resolved with conservative defaults, and M2 measured at 100k. Details in SINKS-IMPORTS.md (bounded answers, item cap) and PERF.md (§"Scrobbles at 100k"). Each step had a test that fails without it and a gate PASS before its commit.

| What | Commit | Test |
|---|---|---|
| Bounded provider answers, capped import items | `512c684` | `chorus-providers/tests/bounded_answers.rs` (each kind one byte over, at the limit, a 64 MiB error page, a length-less 64 MiB stream cut); `json_stream` and Last.fm unit tests with lazily generated giant items |
| MusicBrainz `Retry-After` > 60 s pauses lookups, clamped to 1 h | `3d4ac10` | `musicbrainz_client.rs` `a_long_retry_after_pauses_lookups_clamped_to_an_hour` |
| At most 1,000 events per play (409) | `27af4d0` | `chorus-api/tests/plays.rs` `a_play_holds_a_bounded_number_of_events` |
| One library lookup per distinct text per import | `732253e` | `scrobble/tests.rs` `cached_lookups_match_the_per_listen_path` |
| The outbox passes again at once while a pass is full | `b021de3` | `a_pass_that_hits_its_limit_asks_for_another` |
| Migration 0006 and the unlinked-report rewrite | `a8c64c9` | existing link-management tests; PERF.md before/after |

## Review (session 004, night)

An independent security and correctness pass over all M2 code (ingress, store, outbox, sinks, imports, links, likes), 2026-12-09. Each finding was checked with a failing test first where one could be written, fixed minimally, and gated (`docs/scripts/gate.sh` PASS) before its commit. Design questions it raised are open questions 21–26 above.

### Fixed

| Severity | What | Verified by | Fix |
|---|---|---|---|
| Medium | The like relink sweep (`link_unlinked_likes`, after each scan and on "resolve now") ignored `listen_link_block`: a like whose text a person had unlinked with "keep unlinked" was linked back to the same wrong recording, and the queued ListenBrainz withdrawal was coalesced back into a love | `links_tests.rs` `a_like_unlinked_with_its_key_stays_unlinked_when_the_resolver_runs` failed ("kept unlinked") | `df51d64`: `WriteTx::link_like_found` checks the block in the same transaction |
| Low–medium | No lower time bound on Last.fm 2.0 `track.scrobble`, Subsonic `scrobble` `time=` and `/api/plays` event `at` (LB ingress had both bounds): a clock reset or seconds-sent-as-ms stored 1970 listens that both services then refuse, and wrong totals | new assertions in `chorus-lb/tests/http.rs`, `chorus-subsonic/tests/http.rs`, `chorus-api/tests/plays.rs` all failed (accepted) | `5535ce6`: one rule, `check_listen_time` (enum `ImplausibleTime`), at every ingress; Last.fm answers ignored code 3 |
| Low–medium | Arithmetic overflow, a panic in debug builds and a wrap in release: Last.fm `duration[i]` × 1000; `counts_as_listen`'s `heard × 2` (reachable through `/api/plays` with extreme times) | the Last.fm test panicked "attempt to multiply with overflow"; domain unit test | `5535ce6`: saturating |
| Low | Outbox: after the first request of a pass failed as a whole (service down, timing out), every further batch of that user was still sent, each waiting out the client timeout: 1,000 due Last.fm listens = 20 timeouts in one pass, holding up the other sink and shutdown | `scrobble/tests.rs` outage test saw `[50, 50, 20]` requests | `f0673ea`: a whole-request refusal that isn't about the data settles the user's other batches unsent |
| Low | ListenBrainz `X-RateLimit-Reset-In` × 1000 overflowed on a nonsense header | unit test panicked | `454d615`: saturating |
| Low | MusicBrainz spacing was timed from the *send*, so a slow connect let two requests arrive under the 1 s interval apart (also the cause of the flaky `requests_are_spaced_by_the_interval`, 22 ms apart under load) | the flaky test, reproduced under gate load | `da94b14`: the gate is stamped when the answer arrives |

### Checked, not bugs

| Area | Why it holds |
|---|---|
| Cross-user access (IDOR) | Every listen, like, link, delete and feedback query is scoped by `auth.principal.user()`'s id in SQL; `/1/user/{u}/…` answers 404 for another user's name; link keys are per user |
| Scopes | `scrobble` is required on every ingress (LB 401 / `valid:false`, Last.fm 4/9, Subsonic 50, API 403); capture keys (Atlas) can't scrobble |
| Sealed credentials | XChaCha20-Poly1305, a key derived per purpose (HMAC of `server.key`), AAD binds purpose + user + sink (a sealed token can't be moved to another account); labels are length-prefixed; `Secret` redacts `Debug` |
| Log hygiene | Trace spans log the path only (no query: Last.fm reads carry keys); provider errors never include URLs or bodies with credentials |
| `X-Forwarded-For`, `return_to` | Rightmost-untrusted walk over the configured proxies; `return_to` accepts same-origin paths only |
| CSRF | Session cookies are `SameSite=Lax`, there is no CORS, and every state-changing JSON/PUT/DELETE needs a preflight; the one simple request (`POST /api/listens/resolve`) is harmless |
| SSRF | Every outbound base URL is an admin flag (CLI/env); redirects are never followed |
| Hostile import files | Zip entries are streamed, never extracted (no path traversal); lines capped at 1 MiB; bad rows skipped and counted; items capped at 4 MiB since the night hardening (open question 24, resolved) |
| Outbox state machine | `sent` is final (`settle` refuses it); claims skip acked rows; the 5-minute lease covers crashes; `needs_auth` holds per credential generation; job versions keep an in-flight answer from settling a newer wish; deleting a listen cascades its pending deliveries |
| Units and time zones | ms inside, seconds at the LB and Last.fm boundaries (`from_secs`/`to_secs` saturate); Spotify timestamps are RFC 3339 with offsets |
| Migration 0005 | The `listen_link` rebuild copies every row and keeps its indexes and cascade |
| In-flight delete, resubmits | Both closed: a listen deleted while being sent is deleted there when the answer comes, and deleted listens leave a tombstone (open question 15) [G-048, G-049] |




## Texts not in the library

Owner, 2026-12-14: "no song found" means not found in the metadata engine and at the providers, never
"not in my files", and isn't a question for a person; clear-cut "same song?" cases are chorus's to decide.

- **The sweep** (`scrobble/streams.rs`, chorusd's "listened songs"): unlinked texts of everybody, the most
  listened first, 40 a pass, 3 s apart. A text is judged like a playlist entry (`discover/identify.rs`);
  where the scrobbler sent no length, MusicBrainz's answer gives it. A sure row gets its place in the
  library and the text is linked (method `provider`), so every listen with it follows.
- **Remembered** in `listen_lookup` (migration 0003): each text once, again after two weeks (after a day when
  the look-up failed or only some services answered), or as soon as MusicBrainz has told what it is. Texts
  MusicBrainz has answered about go first.
- **Progress** (`GET /api/listens/unlinked`, `chorusd listens unlinked`): how many texts are linked, waiting,
  guessed, not found, failed or left out; `?state=` lists one of them
  ([REFACTOR-identification](../history/REFACTOR-identification.md) §1). When no provider answers, nothing is remembered.
- **On demand:** `POST /api/listens/links/{key}/find` (History does it on a click, and for the rows on
  screen nobody looked up yet). Nothing unsure is linked by itself.
- **The best guess is kept** (session 022, owner 2026-12-14: "the best guess with a '?', the answer
  remembered"): without a sure row, the likeliest one gets its place (materialised, its cover kept) and
  is kept in `text_guess` (migration 0005) with every row it was chosen from. `GET /api/listens` then
  answers `song: {kind: "guess", track, others}`: History shows it as a song with a "?", plays it, and a
  person's answer links the text. A guess is never a link: statistics and scrobble deliveries ignore it
  ([REFACTOR-one-catalogue](../history/REFACTOR-one-catalogue.md) §7).
- **Every listen says its song:** `ListenDto.song` (`SongIs`: `sure` with the track, `guess`, `silent`,
  `unknown` with how the last lookup ended), so History shows covers, album and artist links for every
  row, owned or streamed, without a second request.
- **How a text is read** (2026-12-22, owner: "make a more general fix … more languages"): as submitted, then
  under MusicBrainz's names, then both without a length that only MusicBrainz gave (it may be another take's).
  The first sure row wins (`readings`, `scrobble/streams.rs`).
- **An artist by any of their names:** `MbRecording::known_as` holds every credited artist's names, and the
  library adds those it knows (`artist_names`), so "平野義久" finds "Yoshihisa Hirano". Answers kept before
  2026-12-22 are asked for again, together (`learn_names`).
- **An upload's title** loses its decorations ("(Official Video)", "Video Oficial", "4K", a channel's name)
  before it is compared (`chorus_domain::upload`), in the languages listed there; what says another take stays.
- **No length anywhere:** the best row is sure when the leading rows agree on artist and title.
- **To check** (History): a listen is shown beside the song it is taken for, with what differs, so a person
  answers with both in sight.
- **Clear matches** (`matching::Score::clear`): the title equal, the artist equal up to its guests, lengths
  within 10 s when both are known. "Possibly wrong" never lists them.
