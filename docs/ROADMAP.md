# chorus: the roadmap (v6, 2026-12-11)

**This is the one document that says in which order chorus is built.** [PLAN.md](PLAN.md) says
*what* chorus is (the experiences, the architecture, the milestones M0–M14);
[GAPS.md](GAPS.md) is the registry of everything not built yet; this file puts every open gap
into a stage, in order. Reports keep naming the M milestones (the owner's standing rule); the
stages here are an ordering inside them.

It replaces the earlier roadmaps (kept in [design/plan-history/](history/)), and it
folds in every decision in memory/decisions_owner.md up to
2026-12-11 and the owner's requests from trying the TUI that day.

## 0. The order now (owner, 2026-12-11)
- **Two lines (owner, 2026-12-11, session 014):**
  - **Line A, the main line (the main session works on it):** stages 1 → 7, **the TUI first**
    (the owner: "the TUI is missing a lot yet, most options and features are not available").
    Work order inside it: CAPABILITIES.md's 24 missing TUI rows in its recommended order, then
    the rest of stages 2–7.
  - **Line B, run by background agents on their own branches:** discovery (stage 8, `discovery`),
    metadata (MD0–MD8, `metadata`, starts when the catalogue job ends) and clean and complete
    (stage 10, which builds on metadata's MD8). Two agents at most at a time; each merges into
    main when its steps are gate-green.
- **Discovery (stage 8) is built now, in parallel**, on its own branch `discovery` in a sibling
  folder outside the repo (the owner dislikes worktree folders inside it), and merged when its
  steps are gate-green.
- **The main line continues as planned: stages 1 → 7**, with **the TUI fixes and client-core
  first** (owner: "the TUI fixes and client are important").
- **Clean and complete (stage 10) comes right after discovery**, ahead of the web (stage 9).
- **The deploy's timing is not important now**; the real gate later is the deploy on the owner's
  server.

- **Metadata is a third parallel track** (owner, 2026-12-11), on its own branch `metadata` in a
  sibling folder, started when the catalogue job's agent slot frees (two agents at most). Its
  steps: MD0 design (`docs/design/METADATA.md`) → MD1 MusicBrainz matching of the owned library
  [G-235] → MD2 covers and artist images [G-102] → MD3 relations, versions, same-name artists
  [G-018, G-019, G-021] → MD4 genres and tags [G-057] → MD5 fingerprints [G-017] → MD6 more
  sources and their consensus [G-134] → MD7 the learned scorer [G-229] → MD8 the tag writer and
  renamer [G-190–G-199]. **The goal is merging sources and their data, and clients that make
  the sources easy to explore**, both to correct errors and just to explore (every value shows
  where it came from). Nothing is written into files before MD8, and then only by hand.
  **MD0 is written** ([design/METADATA.md](design/METADATA.md), session 016): metadata is
  "the whole brain of our app" (owner, 2026-12-11): every inflow (scanner, scrobbles, imports,
  playlists, discovery, outside sources, manual edits) passes through one crate,
  `chorus-metadata`, with one normaliser, one judge with a policy per purpose, per-field claims
  with their sources and a consensus by field policy [G-300–G-308]. The catalogue branch merges
  into `metadata` first; the rule files move into the crate only after `discovery` and `metadata`
  are merged (facade first, move last, METADATA.md §12). Its questions for the owner: §17.

## 1. How the roadmap got here: the earlier orders, and what they taught

| # | When | The order | What changed it |
|---|---|---|---|
| v1–v4 | session 001, 2026-12-08 ([plan-history](history/)) | M0 foundations → M1 server → M2 scrobbles → M3 client-core + TUI → M4 metadata → M5 acquire → M6 web → M7 capture → M8 discovery → M9 radio → M10 radar → M11 Android → M12 desktop → M13 CD → M14 extras | The original linear plan: a server for every player first, then our own clients. |
| v4.1 | session 004 | the same, M5 designed from scratch, M6 ↔ M7 swapped | coldstore's pipeline quality unknown; the web before the capture plugin. |
| v5 | session 005, 2026-12-09 ([old ROADMAP](history/roadmap-2026-12-09-to-12-11.md)) | **phases A–F:** A base schema → B discovery (M8's stream tier pulled forward) → C TUI → D web (a PWA phone client first) → E clean and complete (M4 + M5) → F the rest; deploy after C | **What makes the owner switch:** the owned library and streaming discovery *in one app*; the schema had to be right before any deploy. |
| v5.1 | sessions 007–010 | A extended: API surface, parity checks, mirror redesign, manual edits, settings in the DB, the services refactor; the TUI started early, in parallel; lyrics (C2) pulled forward | "Schema first, then clients"; "every feature with its API and clients in the same change"; the owner tried the TUI and wanted it slick. |
| v5.2 | session 012, 2026-12-11 | **debt first** → shuffle + two-layer queue → offline downloads → sort → recently/most played → smart playlists; phase B *designed* now, built after the debt, "in parallel"; vanilla-parity features registered | The owner's pains (slow builds and tests, half-done features across layers, docs vs reality) and the audit of everything ever asked (167 rows). |
| **v6** | **session 013, 2026-12-11 (this file)** | below | The owner used the TUI on the real library and found daily-use problems; the server holds every key; tags/renamer and discovery answers; one roadmap instead of four drifting order lists. |

**What the history teaches, and how v6 answers it:**
1. **Order lists drift when there are several.** PLAN §10, the old ROADMAP's phases, its "owner's
   order" block and an action plan all said slightly different things. → One order, here; PLAN
   keeps only the milestone table and points here.
2. **Things fall between documents.** Shuffle sat in CONNECT.md's gap list for ten sessions
   without entering any plan; the audit found 16 forgotten requests. → Every open gap is in
   exactly one stage below, checked by a script; a new gap must be given a stage.
3. **"In parallel" never really happened.** Phase B was "in parallel" with the TUI and then with
   the debt; in practice one stream of work runs, plus at most two agents. → Stages are sequential;
   the only parallel work is what runs on another machine or in an agent's worktree without
   touching the same code.
4. **The owner trying the TUI finds the real problems** (missing playlists, ignored `.txt`
   lyrics, an unreadable help, shuffle on the wrong key). → Every stage ends with something to
   try and a check-in; the next stage starts with that feedback.
5. **Half-done features were the main debt** (built in the server, missing in the client).
   → "Done = server + native API + client-core + TUI (+ Subsonic where it has a call; web from
   stage 9)", enforced by the capability matrix test.
6. **The deploy kept moving later** (after A, then after C, and C grew). → A deploy stage with
   a fixed definition (stage 7); the owner says its timing doesn't matter for now.

## 2. The rules every stage follows (from decisions_owner.md)

- **Weigh trade-offs in the owner's order** (session 005): clean and complete → owned and streamed
  seamlessly ("feels like Spotify") → stats → speed like any normal app.
- **The server holds every key and makes every internet call; clients talk only to the server**
  (2026-12-11). Whatever a background job does, a client can ask for on demand.
- **Logic in client-core, the TUI only draws and maps keys** (session 010), so Android and
  desktop get it free. **The CLI is not the owner's interface:** every user-facing action needs a
  UI (session 005).
- **Every feature lands with its API, wire DTOs, client-core method, TUI (and web from stage 9)
  in the same change** (session 007); the capability matrix and the layer parity tests catch
  drift.
- **Debt ratchet:** no DEBT.md number may rise; each stage leaves them equal or lower.
- **Builds through `capped.sh` and the build lock; never wait on a test run** (sessions 008–009);
  the full gate at a merge.
- **Agents:** at most two at a time, each in its own worktree, committing at every compiling
  point; never `checkout .`/stash/`reset --hard`/`clean`.
- **Nothing is pushed, deployed or written to the owner's files without an explicit yes.**
- Prior art first for anything new; credit reuse in CREDITS.md.

## 3. Where we are (2026-12-16)

The numbers are generated, so they aren't repeated here: [GAPS.md](GAPS.md) (what is missing),
[STATUS.md](reports/STATUS.md) (the schema and the API, and who uses them), [DEBT.md](reports/DEBT.md).

| Milestone | State |
|---|---|
| M0 foundations, M1 server | In daily use since the first deploy. Left: an account without the library (G-442), real-log findings (G-451). |
| M2 scrobbles | In use: ListenBrainz, Last.fm, imports, history. Left: better matching of old listens. |
| M3 client-core + TUI | In use. The TUI lacks screens for downloads, offline and sound settings. |
| M4 metadata, M5 tags and renaming | MusicBrainz and the catalogue fill the library. Left: all of the tag writer and renamer (G-190 to G-199). |
| M6 web | In use: library, player, queue, playlists, history, server pages. Left: the artist page (G-446). |
| M8 discovery and streams | In use. Left: the radar, requests, merging search results. |
| M9, M10 recommendations, radar | A first recommender; no radar. |
| M11 phone, M12 desktop | Released since 0.0.1 from one web UI. The phone is the weakest client (G-449); a native one is planned (G-448). |
| M7 | Not started. |
| M14 | The Jellyfin API is built ([JELLYFIN](design/JELLYFIN.md), 2026-12-22); the rest is not started. |

Order now (2026-12-16): 0.0.4; the artist page and an album's artist; the phone; the tag writer; the
account for a friend; Discogs and fingerprints; the native Android app. The stages below are the older plan.

## 4. The stages

Sizes are in sessions (one session ≈ one long working day of this setup).

### Stage 1: groundwork and the debt pay-down (1–2 sessions; M1)
- **The external services inventory** [G-223]: every provider (LRCLIB, MusicBrainz, Cover Art
  Archive, ListenBrainz, Last.fm, AcoustID, YouTube Music/YouTube, SoundCloud, Bandcamp, the
  Spotify scrape, Discogs/Deezer/iTunes/fanart.tv/Wikidata from PLAN §9), whether it needs a key
  or an account, who holds it now, limits, what clients get through the server, **and the
  owner's sign-ups**.
- **Debt paid down** [G-111], measured by DEBT.md: split the 26 long functions and 7 long files
  where it helps readability, cut clippy allows and layer exemptions, decide the 6 ignored tests;
  finish measuring (coverage, cargo-deny, cargo-machete, npm audit) [G-110]; the small M1 items
  (`FileLoc` newtypes, `retired_uid` triggers, stale comments, the services refactor's last
  bits, the 2xx-decode test, Subsonic scans, the playlist-write toggle).
- *Owner tries:* reads the inventory and does the sign-ups.

### Stage 2: shuffle and the two-layer queue, finished (1–2 sessions; M3)
The queue model and three shufflers are merged; left: `r` toggles shuffle, the algorithm a
setting, **shuffle the whole library** [G-224]; the player sends `Advance` (not `Jump`); recency
and play-through weights [G-152]; "Next in queue" / "Next from" headings and a picker [G-154];
the Subsonic play queue [G-153]; the shuffle-metrics command [G-156]. The web queue is in stage 9.
- *Owner tries:* shuffle on real listening; tunes the weights if needed.

### Stage 3: the TUI as a daily driver (2–3 sessions; M3)
- **The client-core audit first** [G-225]: what the TUI computes that every client needs moves
  into client-core (REFACTOR-tui-into-core.md).
- **Now view and help** [G-222], **lyrics on demand and the sync gate** [G-220], **clickable,
  keyboard lyrics** [G-221], **Library control** (filters, sorts) [G-226], the lyrics timing nudge
  [G-034], other sidecar formats [G-094].
- The TUI leftovers: placeholders, configurable columns, the redesign's rest, ranked search,
  touch, volume in Connect, persisted queue intents, mirror and test-kit debt; TUI scans and the
  restore of deleted imported playlists [G-216, G-217].
- *Owner tries:* a day of real listening with the TUI; what still blocks daily use.

### Stage 4: offline downloads (2–3 sessions; M3)
The offline manager, pins, the smart cache and download workers in client-core [G-012], the TUI
first; offline search [G-027]; choosing which copy plays
[G-212, G-213].
- *Owner tries:* pins an album, goes offline, plays it.

### Stage 5: the vanilla player and lists (2–3 sessions; M3, M6 for the web parts later)
In the owner's order: **sort options everywhere** [G-118], **recently and most played** [G-116],
**smart playlists** [G-117]; then browse by composer and by year [G-119, G-120]; then the player:
ReplayGain [G-010], audio robustness and gapless [G-011], crossfade, sleep timer, speed, EQ
[G-114, G-115, G-121, G-125].

### Stage 6: scrobbles and stats finished (1–2 sessions; M2)
The answered-but-unbuilt scrobble questions (Last.fm pause, opt-in forwarding, thresholds tuned
on the owner's real history, want list, title index, MBID upgrade, resolver misses, Spotify 30 s
rule, Maloja split, shared strong links, tombstone race), skip statistics, the scrobble UI and
account management in the TUI [G-086, G-215], imports in the TUI [G-158]; the Last.fm API key once
the owner has it [G-087].
- *Needs the owner:* the Last.fm API account; the ListenBrainz export and Spotify extended
  history for the real-data tuning.

### Stage 7: the first deploy (1 session, **only with the owner's yes**; M1)
Before it: `chorusd.toml` [G-013], the Authelia device-grant check [G-008], the 100k perf run on
the final schema and the budgets [G-029, G-088, G-028], persisted
identify summary and a jobs table with scan cancel [G-003, G-004]. Then DEPLOY.md: a full scan
of the real library on the homeserver, the LB/Last.fm history imported, a Symfonium/Feishin
smoke test, a backup of the database and `server.key`. **From then on migrations are permanent**
(only new `000N_…`).

### Stage 8: discovery on the server (6–8 sessions; M8, with M7, M9, M10 parts)
DISCOVERY.md's B1–B12 with the owner's answers: the extractor sidecar and its automatic,
rolled-back updates; YouTube Music, YouTube, Bandcamp (and **the owner's Bandcamp purchases as
FLAC** [G-219]), SoundCloud; remote streaming and the 25 GB cache; merged search with **a strict
matcher** (a wrong version is worse than "not found"; most music is on YouTube, so aim well above
90 % top-1); the catalogue (both tiers measured on the homeserver first); owning (`like_owns`
setting, `Downloads/` until the renamer exists); LB personalised playlists (retired after 12
weeks, never deleted); the artist graph, release radar, the recommender with a visible
**familiar ↔ adventurous dial**, curation feeds weighted toward YouTube rabbit holes,
soundtracks and friends, with Bandcamp raised; Atlas captures; the TUI Discover view.

### Stage 9: the web, phone first (5–7 sessions; M6)
D1 the installable PWA phone client (library, queue, playback, discovery search, playlists,
love/hate, lock-screen controls); then the full web UI: library, player, playlists, marks,
curation (the review inbox), account and admin pages, imports, scrobble settings, alerts,
shuffle and queue, Discover, settings; the web player as one device per browser.

### Stage 10: clean and complete (M4 + M5; the owner's priority #1)
The tag writer and the renamer/reorganiser as answered on 2026-12-11 (rules over tags and
database values choose the layout, `portable` names with long titles shortened, ID3v2.4,
`CHORUS_RECORDING_ID` written, `curate` applies, imported playlist files never written); the
tagger "at least as good as Picard"; fingerprints (the AcoustID key), relations, works,
versions, genres; CUE sheets, vinyl track numbers; the learned confidence scorer; other lyrics
providers; artist images; TUI curation and editing [G-132, G-133].

### Stage 11: later (M7–M14 rest)
Subsonic bookmarks and jukebox, per-user folders, journal retention, upcoming releases, device
playlists, desktop (Tauri, MPRIS, IPC re-signing), share links, concerts and Blu-ray video,
radio's audio analysis, LB playlists export, a YouTube Music account, federation, WebDAV
locations, internet radio and podcasts (deferred, not refused), CI for the clients; then M11
Android, M12 desktop, M13 CD, M14 extras.

## 5. In parallel (another machine, or an agent's worktree on unrelated code)
- **The catalogue preparation on the homeserver** (popularity ≥ 1 and ≥ 10, compared) [G-172]:
  done in session 013 (≈ 12 GB download and 32 / 53 min per tier; research/17).
- **Design passes** for a later stage (docs only) may run beside a build stage.

## 6. Every open gap, by stage
Generated from [GAPS.md](GAPS.md) on 2026-12-11 (184 open: 169 missing, 15 partial); each id is in
exactly one stage. A new gap is added to a stage here when it is registered.



#### Stage 1 Groundwork and debt: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-232 | missing | M1 | The perf review's open findings (research/16): identify off the writer, a `title_key` column, the TUI window, lazy art sources and blocking… |
| G-223 | missing | M1 | External services inventory: every provider, key or account, who holds it, limits, what clients get through the server, the owner's sign-ups;… |
| G-110 | partial | — | Debt measured: a generated `docs/reports/DEBT.md` and a gate ratchet (no number may rise) over code quality (clippy allows, TODOs, ignored or failing… |
| G-111 | partial | — | Debt paid down after it is measured (G-110) (owner, 2026-12-11: "pay it before continuing"); session 013 paid part: clippy allows 99 → 55, test… |
| G-058 | missing | M1 | `FileLoc`/`LibDirs` newtypes, so forgetting a file's directory is a compile error |
| G-061 | missing | M1 | `retired_uid` triggers for tracks and copies |
| G-063 | missing | M1 | Stale comments in the schema and store modules (the tables-only banner, A3 wording, old migration numbers, scanner stage 5) |
| G-077 | partial | M3 | Test: every 2xx answer of the API decodes in client-core (`tests/layers.rs::every_2xx_answer_decodes_in_client_core`, session 012; 28 operations… |
| G-196 | done | M1 | Playlist file writes behind a `playlist_files` toggle (default on), written when a playlist changes (debounced), `playlist_sync_secs = 0` no… |
| G-218 | missing | M1 | Subsonic: `startScan` and `getScanStatus` (the native API has scans; the dispatcher has no such method) |

#### Stage 2 Shuffle and queue: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-015 | partial | M3 | Shuffle: its own design pass first (the shared queue, exclusions, ratings, smart orders, prior art), then built |
| G-113 | partial | M3 | The two-layer queue (Spotify): the context (album, playlist…) plus the user's own queue on top; Play next = front of the user queue, Add to queue… |
| G-151 | partial | M3 | Shuffle state in the shared queue end to end (SetShuffle, permutation, repeat-all boundary rule) **Built (session 013):** SetShuffle, the stored… |
| G-152 | partial | M3 | Taste weights for weighted shuffle (love, ratings, recency) computed on the server |
| G-153 | missing | M1 | Subsonic play queue mapping for the two-layer queue (savePlayQueue/getPlayQueue) |
| G-154 | partial | M3 | TUI: shuffle toggle, algorithm picker, "Next in queue" vs "Next from" |
| G-156 | missing | M3 | A shuffle-metrics command over a real database (repeat distance, runs, fairness) |
| G-224 | missing | M3 | Shuffle controls (owner, 2026-12-11): `r` turns shuffle on/off, the algorithm is a per-user setting, and "shuffle the whole library" as a context… |

#### Stage 3 TUI daily driver: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-225 | missing | M3 | The client-core audit: move what every client needs out of the TUI into client-core (REFACTOR-tui-into-core.md), extend the TUI-uses-only-core… |
| G-222 | missing | M3 | TUI Now view and help rework (owner's screenshot, 2026-12-11): title/artist/album once, Up next below the visualiser, bigger art and more room, a… |
| G-220 | done | M3 | On-demand LRCLIB lookup the client triggers (`POST /api/library/recordings/{id}/lyrics/fetch`, an API port sharing the sweep's rate-limited… |
| G-221 | missing | M3 | TUI lyrics clickable and keyboard-driven: select a line, Enter or a click seeks to it, scrolling pauses auto-follow (owner, 2026-12-11) |
| G-226 | missing | M3 | TUI Library control: filters (loved, rated, format, added) and the Library's sort options ahead of G-118 (owner, 2026-12-11: "the library needs… |
| G-064 | missing | M3 | TUI placeholders: Discover, the visualiser, the palette (cover art and synced lyrics built in session 012) |
| G-065 | missing | M3 | `connect::follow_sync`, unused by the TUI: keep it or fold it into `session` |
| G-066 | missing | M3 | `Mirror::list` takes the kind as a string: a `DocKind` enum |
| G-067 | missing | M3 | A track id → document index in the mirror (perf at 100k) |
| G-068 | missing | M3 | A shared `chorus-testkit` dev crate for the in-process test server |
| G-070 | missing | M3 | Configurable queue columns in the TUI |
| G-079 | partial | M3 | The TUI redesign: cover column, accent from the cover, borderless, player bar, popups, touch (merged 319253c, session 012); what is left is the… |
| G-090 | missing | M3 | TUI search: the server's ranked search (typo tolerance) as the online upgrade |
| G-091 | partial | M3 | TUI keys and touch: mouse taps and wheel everywhere built (session 012); multi-select and the lyrics keys still missing |
| G-016 | missing | M3 | Volume as part of Connect's `PlayerView` |
| G-009 | missing | M3 | Pending queue intents persisted in the mirror (a crash loses unsent offline queue edits) |
| G-034 | missing | M4 | A per-copy lyrics timing offset (`lyrics_offset`) and a user's nudge (the text's own `[offset:]` is applied since session 012) |
| G-094 | partial | M4 | Lyrics sidecars other than `.lrc`: `.txt` built (session 013, c295e60); `.elrc`, `.ttml`, `.srt` left |
| G-216 | missing | M3 | TUI: start a library scan and follow its progress (scope `curate`; client-core has `start_scan`, `scan_status`) |
| G-217 | missing | M3 | TUI: the deleted imported playlists and their restore (client-core `deleted_imports`, `restore_import`) |

#### Stage 4 Offline: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-012 | missing | M3 | The offline manager: pins, the smart cache, download workers, local files first (ROADMAP C1) |
| G-025 | done | M3 | Offline playlist editing beyond entries (owner: wanted, not a priority) |
| G-027 | done | M3 | Offline search over playlists and the user's lists; typo tolerance offline |
| G-212 | missing | M3 | TUI: choose which copy plays (copy pins and copy rules; API and client-core have them, the album page only lists copies) |
| G-213 | missing | M3 | client-core and TUI: play one chosen copy (`/stream/copies/{id}`); the player always streams the track's preferred copy |

#### Stage 5 Vanilla player and lists: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-118 | missing | M3 | Vanilla parity: sort options on every list in every client (owner's order: step 3) |
| G-116 | missing | M6 | Vanilla parity: recently played and most played lists (owner's order: step 4) |
| G-117 | missing | M6 | Vanilla parity: smart playlists (rules over the library and listens, Navidrome `.nsp`-style; owner's order: step 5) |
| G-119 | missing | M6 | Vanilla parity: browse by composer (the credit roles exist in the schema) |
| G-120 | missing | M6 | Vanilla parity: browse by year and decade |
| G-010 | missing | M3 | ReplayGain: EBU R128 loudness measured at scan time on the server, applied by the client |
| G-011 | missing | M3 | Audio engine robustness: reopen on a device change, HTTP read retry, a real multichannel downmix, resampling across a gapless seam |
| G-114 | missing | M3 | Vanilla parity: crossfade (PLAN §7: the engine does it; not built) |
| G-115 | missing | M3 | Vanilla parity: a sleep timer |
| G-121 | missing | M3 | Vanilla parity: playback speed |
| G-125 | missing | M3 | Vanilla parity: an equaliser (PLAN §7: the engine does EQ; not built) |

#### Stage 6 Scrobbles and stats: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-227 | missing | M2 | YouTube Music listening history import from Google Takeout (owner, session 009: receiving YouTube Music and Spotify plays "is important"; only the… |
| G-234 | missing | M2 | Last.fm without Pro (since 2026-12-01 read methods and `track.love`/`unlove` answer error 33 "Pro Required"; `track.scrobble`, `updateNowPlaying`… |
| G-055 | missing | M2 | Q21: a Last.fm installation-key error pauses Last.fm server-wide and alerts the admin |
| G-080 | missing | M2 | Q3: forwarding imported listens is opt-in per import |
| G-081 | missing | M2 | Q18: matching thresholds tuned on the owner's real history, borderline cases reviewed in a UI |
| G-082 | missing | M2 | Q20: a MusicBrainz match for a song not owned feeds LB loves and a "listened but not owned" list |
| G-083 | missing | M2 | Q27: the normalised-title index for the resolver's text step |
| G-084 | partial | M2 | Q28: a later listen's MBID upgrades an earlier text link (built session 012; the real-data run the owner asked for is still to do) |
| G-085 | missing | M2 | Resolver misses: `feat.` credits against the main artist; Ghost's "Hunter’s Moon" |
| G-137 | missing | M2 | Spotify import listen rule: rows of tracks not in the library count from 30 s (Q10), library tracks get the listen rule once linked; today every… |
| G-138 | missing | M2 | Maloja's `"Main • Feature"` artist strings split at import (decided, owner delegated); the importer still keeps the raw names |
| G-139 | missing | M2 | Strong (MBID/ISRC) listen links shared between users (Q6/Q19); `listen_link` is per user (one user today, so low priority) |
| G-047 | missing | M2 | Audioscrobbler 1.2, Last.fm's browser auth as ingress, LB `listen-count` (no client of the owner's needs them) |
| G-048 | missing | M2 | A listen deleted while its delivery is in flight may reach LB (a "delete at LB by time" tool) |
| G-056 | missing | M6 | Skip statistics from short plays |
| G-086 | missing | M6 | The scrobble UI: history, stats, link fixing (web, and the TUI where it fits) |
| G-087 | missing | M2 | The installation's Last.fm API key (the owner creates it; mocked until then) |
| G-158 | missing | M3 | TUI: listen-history imports (start, progress, reports; client-core has them; CAPABILITIES.md) |
| G-215 | missing | M3 | TUI: link and manage scrobble accounts (ListenBrainz token, Last.fm link, on/off, retry, remove); Settings lists them read-only (owner: every… |
| G-050 | partial | M2 | Q11: `/api/sinks` built; the settings page waits for the web |

#### Stage 7 First deploy: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-233 | missing | M1 | Real-client checks before the deploy: Cast plays a signed stream URL; Symfonium and Feishin play with an apiKey (PLAN §11) |
| G-013 | missing | M1 | A bootstrap config file (`chorusd.toml`: database path, listen address, secrets) with flags overriding it (owner, sessions 005 and 007) |
| G-008 | missing | M1 | The Authelia client for the device grant, untested against Authelia (deploy session) |
| G-029 | partial | M1 | The 100k-track perf run on the final schema (A7): run in session 013, every budget met except peak PSS 282 MiB (budget 256); search p99 is the… |
| G-028 | missing | M1 | Perf levers not tried: query shape, PGO, `target-cpu`, another allocator |
| G-456 | done | M1 | Sync by batches, a socket whose death shows, one runtime for background work, bursts of skips |
| G-454, G-455, G-458 | missing | M1 | Sync by batches, a socket whose death shows, one runtime for background work, bursts of skips |
| G-470, G-471, G-472, G-473, G-474, G-475 | missing | M1 | Sync and offline: likes past 10,000, an unsent playlist deleted, a server at a new address, a write that always fails, a late seek, plays from a wrong clock |
| G-457 | missing | M2 | The scrobble outbox's waiting after a failure |
| G-003 | missing | M1 | Persist the last scan's identify summary (in memory only) |
| G-004 | missing | M5 | A durable general jobs table; cancelling a scan |

#### Stage 8 Discovery (now, in parallel): its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-160 | missing | M8 | `chorus-extract` sidecar (yt-dlp as a library + ytmusicapi): typed JSON-lines protocol, sandbox, Rust supervisor (timeouts, restart, memory cap),… |
| G-161 | missing | M8 | Extractor updates: versioned venvs, PyPI SHA-256 verification, canary suite before the swap, atomic swap, 30-minute watch with automatic rollback,… |
| G-162 | missing | M8 | `StreamProvider` trait; YouTube Music (filtered search, album, artist + related, watch, explore) and YouTube adapters (B1) |
| G-163 | missing | M8 | Bandcamp adapter: HTTP search, resolve through the sidecar (B2) |
| G-164 | missing | M8 | SoundCloud adapter: search, HLS AAC resolve, numeric ids (B2) |
| G-165 | missing | M8 | Signed hit ids and materialising a hit into recording + `copy(kind=remote)` on play/like/playlist/pin/scrobble, matched by ISRC or name +… |
| G-166 | missing | M8 | Remote streaming: resolve, URL cache until expiry, ranged fetch, tee into the cache, remux without re-encoding, re-resolve on expiry, pre-resolve… |
| G-167 | missing | M8 | The stream cache: `stream_cache_bytes` default 25 GB, LRU eviction, pins outside the cap (owner, 2026-12-11), cached copy evictable when a local… |
| G-168 | missing | M8 | Owning a song downloads it into the normal library (owner, 2026-12-11): the downloads library directory, Picard-compatible tags, scanner merge (B8) |
| G-169 | missing | M8 | Merged search: library + catalogue + providers, deadline streaming, clustering of the same song, ranking rules (owned first on ties,… |
| G-170 | missing | M8 | Search-quality work item (owner: must beat the 75–80 % of the ytm corpus work): the stream matcher with duration, album, typed version words,… |
| G-171 | missing | M8 | The search-quality corpus: live runs by hand record the answers, the gate replays them as a ratchet (owner's answer A) (B5) |
| G-172 | done | M8 | The one-off catalogue preparation script, outside chorus, run on the homeserver for both tiers and compared (owner, 2026-12-11): popularity ≥ 1… |
| G-173 | missing | M8 | `chorus-catalogue`: import of the prepared `catalogue.db`, read-only lookups by ISRC/Spotify id/UPC, FTS5 candidates, the `catalogue_link` pass (B6) |
| G-307 | missing | M8 | The two-way discovery contract: `Wanted`, the alias book without channel names, stream evidence as claims (METADATA §8) |
| G-174 | missing | M8 | Spotify CSV (Exportify) → playlist, unmatched rows kept with hints (B7) |
| G-175 | missing | M8 | The `request` table (like-to-own, pin, capture, want, hole) and its lifecycle; the queue half of G-035 (B8) |
| G-176 | missing | M8 | Fill holes from the catalogue's album track lists; lossy-only and transcode-suspect reports (B9) |
| G-177 | missing | M8 | Listened-not-owned list matched to the catalogue, stream looked up on play (owner, 2026-12-11); the discovery half of G-082 (B9) |
| G-178 | missing | M8 | Remote entries in playlist files: provider URL as the location + `remote=` on the `#EXTCHORUS:` line; read by key and by URL shape (B3) |
| G-179 | missing | M8 | Subsonic `search3` remote results, opt-in per device (owner, 2026-12-11) (B5) |
| G-180 | missing | M8 | ListenBrainz personalised playlists (Weekly Exploration, Weekly Jams…) imported as external playlists, tuna's F8 ported (owner, 2026-12-11) (B10) |
| G-181 | partial | M9 | The artist graph: MB relationships, LB similar artists, YouTube Music related, Last.fm similar, catalogue genres/co-credits; `artist_similarity` (B10). **Built:** MB bands and members, LB similar artists, catalogue co-credits (`shared_songs`), all in `artist_edge`. Left: YouTube Music related, Last.fm, catalogue genres |
| G-182 | missing | M10 | Release radar from followed artists: LB fresh releases, MB release-group browse, YouTube Music artist pages; the `release_radar` playlist (B10) |
| G-183 | missing | M9 | Our own recommender (owner: no charts, real discovery): candidate generators, personal ranker with source priors learned from outcomes, diversity… |
| G-184 | missing | M9 | Human curation feeds: LB similar users, Bandcamp tags and fan collections, Bandcamp Daily, blog RSS, radio station plays (B11) |
| G-185 | missing | M7 | Atlas captures: `POST /api/captures` (URLs per provider, Spotify via the catalogue, `♪ a – t`), the Captured playlist, `♪!` requests (B12) |
| G-186 | missing | M8 | client-core `discover` module and the TUI Discover view (shelves, source badges, whys, own / not interested) |
| G-189 | missing | M8 | Provider and extractor health surfaced to clients: `/api/discover/providers`, alerts for a failed canary or a rollback (with G-033) (B1) |
| G-219 | missing | M8 | Bandcamp purchases: sign in to the user's Bandcamp account and download the FLACs of their collection into the library (owner, 2026-12-11) |
| G-007 | missing | M8 | Streaming segments, remote and disc copies (`/stream/copies/{id}` answers 404 for them) |
| G-035 | missing | M5 | Requests and acquisitions (like-to-own, captures, the want list) |

#### Stage 9 Web and phone: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-228 | missing | M6 | Wrapped (monthly and yearly, shareable cards) and the artist-family stats toggle (owner, sessions 001 and 005: "full stats + Wrapped"; family… |
| G-231 | missing | M6 | chorusd serves the built web UI, so the `/pair` approval page is reachable without a separate web server (open since session 004) |
| G-200 | missing | M6 | Web: library browsing (albums and editions, artist pages, a song's details and copies, library totals, covers) and search (API, Subsonic and… |
| G-201 | missing | M6 | Web: the player (a track's stream, lyrics, listens recorded) and the shared queue with Chorus Connect; the device per browser is G-140, shuffle… |
| G-202 | missing | M6 | Web: playlists (browse, create, rename, copy, delete, entries, history and undo, members, folders, restoring a deleted import); the transfer… |
| G-203 | missing | M6 | Web: a person's marks (love and hate, ratings, stars, hides, the journal with undo, copy pins and copy rules) |
| G-204 | missing | M6 | Web: curation (the review inbox, library history and undo, edits, merges and splits, credit rules, scans) |
| G-205 | missing | M6 | Web: the account page (own devices and app passwords, password change, log out everywhere, personal settings, this device's stream quality);… |
| G-206 | missing | M6 | Web: the admin pages (users, every user's devices, library folders, jobs, every user's scrobble accounts, importing a playlist folder, writing… |
| G-155 | missing | M6 | Web: shuffle and the two-layer queue UI |
| G-187 | missing | M6 | Web: Discover, merged search with sources, holes, requests |
| G-305 | missing | M6 | Web: the sources explorer and the side-by-side release comparison (METADATA §11) |
| G-140 | missing | M6 | The web player registers one device per browser on its first play (Q5) |
| G-131 | missing | M6 | The web import page shows the "deleted before" count next to "already there", the playlist page a "Transfer ownership…" control and the settings… |
| G-096 | missing | M6 | The LRCLIB on/off switch on the web settings page |
| G-033 | partial | M6 | In-app alerts (`notification`): a paused Last.fm, an account needing credentials, a review waiting. **Built (session 013):** `GET /api/alerts`… |
| G-014 | missing | M6 | Track details embedded in the queue DTO, if the web UI wants them |
| G-024 | missing | M6 | After a split, list the likes, ratings, stars and entries left on the original so the owner can move any by hand (the owner's chosen option) |
| G-092 | missing | M6 | Server settings not in the DB yet: the transcode cache budget, a scan schedule; the web admin page for settings |
| G-101 | missing | M6 | Cover thumbnails as AVIF/WebP with content-addressed `immutable` URLs (JPEG thumbnails at five edges built in session 012) |
| G-001 | missing | M1 | Deleting a user: shared playlists go to the oldest other editor, private ones are deleted (schema audit Q3); listens and scrobble accounts still… |
| G-023 | missing | M1 | A playlist's history of renames, folder moves and member changes |

#### Stage 10 Clean and complete (right after discovery): its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-235 | missing | M4 | MusicBrainz matching of the owned library: releases, recordings and artists looked up (by the MBIDs and ISRCs the files carry, then by search with… |
| G-300 | missing | M4 | The `chorus-metadata` crate: facades, one `Source` enum, observations, claims, field policies, one feature extractor, purposes, length profiles (METADATA MD1.2) |
| G-301 | missing | M4 | One name fixture for every normal form; the Python ports checked in the gate (MD1.3) |
| G-302 | missing | M4 | Per-field provenance: `source_record`, `claim`, `lookup_cache`, `catalogue_link`, consensus materialised (MD1.4) |
| G-303 | missing | M4 | The sources explorer API: per-field sources, source records, on-demand lookup, link / unlink / use a source's value (MD1.8) |
| G-304 | missing | M3 | TUI: the Sources panel and the lookup screen (MD1.8) |
| G-306 | missing | M4 | C-day: the rule files moved into `chorus-metadata` after the discovery and metadata merges; no verdict may change |
| G-308 | missing | M4 | `metadata-report.py`: coverage, disagreements, auto / review / none, the wrong-link audit (MD1.9) |
| G-229 | missing | M5 | The organiser AI: the learned confidence scorer (MusicBrainz-dump pairs extracted once on the laptop, synthetic transcodes, review decisions as… |
| G-230 | missing | M5 | slskd/Soulseek as a lossless acquisition source (owner, session 001: "slskd, everything") |
| G-190 | missing | M5 | Tag writer core: the typed Picard-compatible mapping (`TagField` × ID3v2.4/2.3, Vorbis, MP4, APE; typed values) and the native read-modify-write… |
| G-191 | missing | M5 | Tag write safety: fingerprint + raw-tag-hash precondition, temp copy, verification (raw tags and audio payload hash), fsync + rename + directory… |
| G-192 | missing | M5 | The library-op intent log (`library_op`, `library_op_item`), start-up crash recovery, `tag_write` journal events and their undo (all-or-nothing… |
| G-193 | missing | M5 | Path templates: the typed grammar (rules, fields, filters, optional groups), sanitiser profiles, saved named templates, the default that… |
| G-194 | missing | M5 | Renamer/reorganiser: move planner and dry-run preview with typed refusals, ordering, sidecars (`.lrc`, covers), chorus' playlist rewrites, apply… |
| G-195 | missing | M5 | The scanner recognises files moved outside chorus by content (size + tags hash, or audio hash) and keeps their file row instead of missing + new |
| G-197 | missing | M5 | Tag-write and move routes, wire DTOs, OpenAPI, `chorusd tags`, `moves` and `templates` commands and client-core methods |
| G-198 | missing | M3 | TUI: tag editor (library / file / new columns, several files), write preview and reorganise screens |
| G-199 | missing | M6 | Web: tag editor, write preview, reorganise screen and the template editor with a live check |
| G-134 | missing | M5 | The tagger, "at least as good as Picard" (owner, session 005): multi-source consensus (MusicBrainz, Discogs, Deezer, Bandcamp, iTunes, AcoustID),… |
| G-135 | missing | M5 | The library reorganisation: a job recreating the folder structure on disk (owner, session 009: paths are data, not identity), and the old-copy… |
| G-017 | missing | M4 | Audio hashes and fingerprints (`Fingerprinter`: fpcalc; AcoustID key from 2027-01-01); finding a file moved and retagged at once |
| G-018 | missing | M4 | Artist relations filled (MusicBrainz, curation) and artist families |
| G-019 | missing | M4 | Versions and works filled (`recording_relation`, `work`) and the "same song" view |
| G-020 | missing | M5 | Edition facts decided per folder by majority vote (the first file decides today) |
| G-021 | missing | M4 | Splitting an artist into two same-name artists (waits for MusicBrainz ids) |
| G-022 | missing | M5 | Splitting copies on the same track (the same song in two formats) |
| G-057 | missing | M4 | The "tables only" group filled by later milestones (works, series, labels, images, tags, genres…; `lyrics` filled in session 012) |
| G-059 | missing | M1 | Tag reading: vinyl-style track numbers ("A1"); ffmpeg's `TXXX:RELEASETYPE`/`TXXX:MEDIA` and APEv2 `DATE` |
| G-060 | missing | M1 | CUE sheets parsed into segments |
| G-062 | missing | M5 | Deciding review kinds other than the three merges |
| G-072 | missing | M5 | Remaster vs original: not measured |
| G-093 | missing | M4 | Lyrics: songLyrics v2 (`enhanced=true`: kinds, word cues), choosing or hiding a version, a user's own lyrics |
| G-095 | missing | M4 | ID3 `SYLT` lyrics with MPEG-frame timestamps (skipped with a log line) |
| G-097 | missing | M4 | Musixmatch and Genius lyrics providers (unofficial APIs, last resort, each switchable); NetEase/QQ word-synced lyrics |
| G-102 | missing | M4 | Artist images, release-group art and the Cover Art Archive as cover sources |
| G-132 | missing | M3 | TUI: the review inbox and the journal (moved from A6 to phase C; the owner's TUI order Settings → Exploring → review) |
| G-133 | missing | M3 | TUI: editing (library and playlist edits; low priority, the web UI first, "still will need to be done eventually") |

#### Stage 11 Later: its gaps

| Id | Status | M | What |
|---|---|---|---|
| G-030 | missing | M1 | OpenSubsonic bookmarks (`bookmark` table) |
| G-041 | missing | M1 | Per-user library folders (`user_library_dir`; owner: later) |
| G-042 | missing | M1 | A retention rule for old `mark` journal events |
| G-122 | missing | M1 | Vanilla parity: Subsonic jukebox mode (`jukeboxControl`, the server plays) |
| G-037 | missing | M10 | Release radar's upcoming releases (`radar_release`) |
| G-073 | missing | M11 | Device playlists with the phone's offline sync |
| G-026 | missing | M12 | Re-signing mirrored URLs for the desktop web UI over IPC |
| G-071 | missing | M12 | Full MPRIS (TrackList, Playlists) for the desktop |
| G-031 | missing | M14 | Public share links (`createShare`) |
| G-039 | missing | M14 | Concerts and setlists as their own tables (owner: later) |
| G-141 | missing | M14 | Video playback for the Blu-ray concerts (chapters as songs, video in clients with a screen; owner: lowest priority, the very end) |
| G-460 | missing | M14 | The Jellyfin API: HLS in short pieces |
| G-461 | missing | M14 | The Jellyfin API: its apps as Chorus Connect players |
| G-462 | missing | M14 | The Jellyfin API: found on the network |
| G-036 | missing | M9 | Radio's audio analysis and embeddings |
| G-069 | missing | M9 | ListenBrainz playlists beyond the personalised ones G-180 imports: exporting chorus playlists to ListenBrainz and following other users' (an… |
| G-188 | missing | M8 | A YouTube Music account integration (owner, 2026-12-11: none now, maybe later, kept separate) |
| G-040 | missing | — | Federation between servers (`domain`, `peer`, activities): interesting, not planned |
| G-045 | missing | — | Web/WebDAV library locations (`library_dir.kind`) |
| G-123 | missing | — | Internet radio stations: deferred, not refused (owner, 2026-12-11: never used them, "could add them later if needed") |
| G-124 | missing | — | Podcasts: deferred, not refused (owner, 2026-12-11: "could add them later if needed"; session 008 said "music only, forever") |
| G-136 | missing | — | CI with the clients: Windows and macOS jobs, an ARM image (native runner), client binaries published in GitHub releases (owner, session 009: all… |

_Written in session-013 — 2026-12-11 (v6: one roadmap from the history of v1–v5.2, the owner's 2026-12-11 answers and TUI feedback; every open gap placed)._
