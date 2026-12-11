# chorus: the working roadmap (after session 005's decisions)

[PLAN.md](PLAN.md) says *what* chorus is and lists the milestones. This file says **in which order we build it from here, what each phase ends with, and how we know it's done**. It folds in every decision of session 005 (memory/decisions_owner.md): the reordered milestones, the base schema scope, the organiser AI, and the build limits.

**Rules that apply to every phase:**
- Every step ends with its crates' tests and clippy green and a commit, then `update-history.sh` and the session log. **The full gate (`bash docs/scripts/gate.sh`) runs at the end of a phase** (owner: it takes too long per step).
- **Builds go through the local `capped.sh` wrapper** (a systemd scope: memory, swap and CPU capped, nice 19), one crate at a time with `-p`, output to a log file. 16 jobs got cargo OOM-killed on 13 GB, and 4 uncapped jobs froze the desktop.
- **What is missing is measured:** every "not built / later / still open" item of the design docs has an id in [GAPS.md](GAPS.md), with a generated status table; the gate fails on an untracked one.
- Prior art first: each phase that builds something new starts with a short survey in `docs/research/`.
- Test against the real library (research/08 numbers), and add regression tests from real strings.
- Nothing is deployed, pushed or written to the owner's files without an explicit yes.

## The owner's order from here (2026-12-11)
The owner's order after session 012, in place of the phase order below where they differ. Ids are
[GAPS.md](GAPS.md)'s; [AUDIT-owner-requests.md](AUDIT-owner-requests.md) checked every earlier
request against this plan. Reports still name the M milestones (the owner's standing rule).

**In progress now (agents running):** synced lyrics (C2, on a branch), the first-sync speed-up
(MIRROR.md §First sync speed, on a branch), and the owner's session-012 answers (playlist
ownership transfer [G-129], the `--read-only-library` lock [G-130], on a branch).

0. **Pay the debt first: measure → ratchet → pay.** A generated `docs/DEBT.md` and a gate ratchet
   (no number may rise) over code quality, test coverage and dependency health [G-110]; the
   feature-propagation check, a capability matrix from the service to the native API, Subsonic,
   client-core, the TUI and the web [G-112]; then pay it down [G-111]. Build times and sizes go
   with it [G-128].
1. **Shuffle and the two-layer queue.** Several shufflers, pickable: pure random, spread/balanced,
   weighted by taste [G-015] (designed: [design/SHUFFLE.md](design/SHUFFLE.md), owner's answers in; gaps G-150–G-156); the Spotify two-layer queue,
   Play next and Add to queue [G-113]. Enter on a track makes its album the context.
2. **Offline downloads:** the offline manager, pins and download workers [G-012] (ROADMAP C1).
3. **Sort options** on every list in every client [G-118].
4. **Recently played and most played** [G-116].
5. **Smart playlists** [G-117].

**In parallel: phase B (discovery), designed properly first** [G-142]: done in session 013,
[research/13](research/13-discovery.md) (the survey) and [design/DISCOVERY.md](design/DISCOVERY.md)
(the design). Phase B is **built after the debt step**; its plan is §Phase B below.

**Writing to the library** (owner, 2026-12-11: "the read-only was for the tests"): chorus may
write to the library; read-only mode stays an option and `--read-only-library` still locks it.
Playlist files are written automatically behind a settings toggle [G-196] (small, any time). The
tag writer (manual only, Picard's mapping) and the renamer/reorganiser (dry-run preview, journaled,
undoable, a template whose default reproduces the owner's layout) are designed in
[design/TAGS-AND-RENAMER.md](design/TAGS-AND-RENAMER.md) [G-190–G-199]; they are scheduled in M5
below, and that doc's open question 10 asks whether to pull them earlier.

**The star rating wins over love/hate** (owner, 2026-12-11: 5★ = love, 1★ = hate, 2–4★ clears
them) [G-143]: small, with step 0 or 1.

### Vanilla parity (features every music app has; owner, 2026-12-11)
Already registered: ReplayGain [G-010], gapless across devices and seams [G-011], offline
[G-012], genres [G-057], stats and history [G-086], radio from a song [G-036]. New:
- crossfade [G-114], sleep timer [G-115], playback speed [G-121], equaliser [G-125];
- sort options [G-118], recently/most played [G-116], smart playlists [G-117] (in the order above);
- browse by composer [G-119] and by year/decade [G-120];
- Subsonic jukebox mode [G-122];
- internet radio [G-123] and podcasts [G-124]: **owner to decide scope** (earlier decisions say
  "no radio stations" and "music only, forever").

## Where we are (2026-12-10, session 010)
| Milestone | State |
|---|---|
| **M0** foundations | Done. |
| **M1** server core | Done except its wrap-up: the 100k-track perf harness on the final schema (A7, next). Native pairing and the IdP device flow are merged. |
| **M2** scrobbles | Core done. Left: the settings page (M6/D), the Last.fm API account, SCROBBLES.md questions 21, 27 and 28, the perf budgets. |
| **Phase A** base schema | **A1–A6 done, and the schema is finished** (the owner's rule: every existing table has its final keys and shape before any client). A6 (API) closed in session 008, and the manual edits split out of it were built in the same session (artist merge, move a track, credit rules, the default edition, the per-user journal; [design/MANUAL-EDITS.md](design/MANUAL-EDITS.md)). The schema phase (sessions 009–010): album pins per edition, several library folders, settings in the DB, then the [schema audit](design/SCHEMA-AUDIT.md), with answers 1–4, 6, 7 and 10 built, 5 designed and 8–9 needing nothing now. **Left: A7**, whose docs half is written (STORE, IDENTITY, ARCHITECTURE, INDEX); the 100k-track perf run is next. |
| **M3** client-core + TUI | client-core: API client (~60 methods), player, audio engine, Connect, queue sync, plays outbox. **Mirror redesigned (session 008, MIRROR.md):** DTO documents + reference index, bulk snapshot routes, `Reads` for server and mirror, the API/mirror parity test, the safe-write outbox, the `Client` facade. The TUI only logged in (98 lines). **Session 010: the TUI rebuild started early, in parallel with A7 (the owner's call),** so the owner can try it before phase B; phase B only fills its Discover view. |
| **Phase B** discovery (M8 stream tier) | Designed (session 013: research/13, DISCOVERY.md, G-160–G-189); built after the debt step. |
| **M6 / phase D** web | Login and pairing screens only; generated types are current. |
| M4, M5, M7, M9–M14 | Not started. |

**The owner's order inside A6's close-out (session 007):** finish the API → check nothing is left unexposed → the wire → the mirror redesign → manual edits → roots and settings in the DB. Clients after that: the TUI and the web UI first (the web UI with two adapters: the server in a browser, client-core over Tauri IPC on the desktop).

- **The deploy is on hold** until after phase C (the owner's call).
- **Done:** the survey of local AI models for the N100, [research/10](research/10-organiser-models.md): yes, it can run them.

## Phase A: the base schema (A1–A6 done; A7 left)
The order of [REFACTOR-base-schema.md §14](REFACTOR-base-schema.md), each step with its own tests:

| Step | What | Done when |
|---|---|---|
| A1 ✅ | **Names and credits** in chorus-domain/services: `name_key` (NFKC, case fold, `&`→and, keep marks, drop "the" for artists), sort keys with the romanised name, the credit splitter (multi-value tags → strong separators → weak separators only for known artists), **every value** of multi-value tags read (`text()` reads only the first today) | Regression tests from research/09 C5's real strings pass: `Black Country, New Road` stays one artist; "A; B" splits; King Gizzard variants share one key |
| A2 ✅ | **The new `0001`** (store layer only): every table of §3–§12, including the per-user tables, playlists, genres, lyrics, `event`/`redirect`/`review_item`/`match_label`, scrobbles re-pointed. Old migrations 0001–0006 are folded in. Store tests rewritten, `.sqlx` regenerated | `cargo test -p chorus-store` green; the schema doc matches the SQL |
| A3 ✅ | **The scanner on the new model:** library roots + provenance, `file` + `file_tags` history (every version ever seen), copies with segments (CUE parsing), grouping into release groups by evidence (never by a unique tag key), ISRC/MBID evidence, the journal + redirects, review items for doubtful merges | The real-library scan meets research/08's goals: the 12 ISRC-split pairs merge, the 12 edition groups are grouped, `release_group` has rows, all 368 Originals files have a provenance, King Gizzard is one artist |
| A4 ✅ | **Scrobbles, likes, stars, ratings and exclusions** on the new targets (`play` → copy + recording; merges move rows, never cascade-delete) | The M2 e2e tests are green; an LB/Last.fm import gives the same counts as before |
| A5 ✅ | **Playlists:** store, API, `Playlists/<user>/<folders>/` as M3U8 + XSPF (atomic writes, hash-based detection of outside edits, two-way), import of the existing ones where they are; entries point at recordings, unmatched entries are kept | A round trip DB → files → edit outside → rescan keeps every entry and the order. **Done (session 006):** see REFACTOR-base-schema.md §14 "A5 as built"; the playlist routes moved to A6 |
| A6 ✅ | **API:** the `chorus-wire` crate (DTOs shared with client-core, `openapi.json` byte-identical first, then blessed with the new shapes), uuids in the API, redirects served for merged ids, hidden songs never sent to Subsonic apps, the client mirror on uuids; **the curation API** (session 006): the review inbox (list with evidence, accept/reject, batch), the journal (history per entity and global, undo of any event), manual edits as `user_override` rows that the scanner never overwrites (merge, split, rename, correct a field, move a track to another release, pick the default edition), each one an undoable event; a TUI view of the inbox before the web UI (phase D); **every capability reachable over `/api` with the right scope**, planned route by route in [design/API-SURFACE.md](design/API-SURFACE.md) | The OpenAPI test and the TS client are regenerated; client-core tests pass against the new server. **Done (session 008, manual edits included).** The TUI inbox view moves to phase C |
| A7 | **Docs:** STORE.md, IDENTITY.md (marked implemented, the corrections of §13), ARCHITECTURE.md, INDEX.md; **M1 wrap-up:** the perf harness at 100k tracks on the new schema | Perf numbers recorded in PERF.md; budgets proposed for the owner. **Docs half written (session 010)**; perf run next |

**No deploy yet:** the owner chose to deploy **after phase C** (the TUI), so phases A–C run against local dev databases. Until then, schema changes may still be folded into `0001`.

## Phase A close-out and forgotten items (session 010 audit of the owner's decisions)
Checked against decisions_owner.md; each item was decided by the owner and isn't built yet.

Ids are [GAPS.md](GAPS.md)'s; its table has each one's status.

- **Session 010's requests:**
  - splitting what the scanner joined: **done** (`fdc9783`);
  - undo of playlist edits: **done** (`168f6b1`);
  - a real **read-only library mode** (no writes under the library; playlist import still reads) [G-074], with the playlist files imported server-side at scan time [G-089];
  - the **services refactor** (adapters never touch the store; a test forbids it) [G-075];
  - tests that the **TUI uses only client-core** [G-076], and that **every 2xx answer decodes** in client-core [G-077];
  - a **written offline plan** (what works offline, what doesn't), enforced by a test [G-078];
  - **shuffle: its own design pass first** (owner: "pay attention to how we do the shuffle"): how it's modelled in the shared queue, how exclusions, ratings and smart orders play in, prior art. Designed in [design/SHUFFLE.md](design/SHUFFLE.md) (session 012–013) [G-015, G-150–G-156].
  - the 100k-track perf run (A7; owner: "not too important now") [G-029] and the budgets [G-088].
- **Scrobbles (M2), answered but not built:**
  - Q17: MusicBrainz lookups on by default [G-054];
  - Q21: a bad installation Last.fm key pauses Last.fm server-wide [G-055];
  - Q12: love by MSID: **done** [G-051];
  - Q15: listen tombstones [G-049];
  - Q16: Subsonic rating 5 → love, 1 → hate [G-053];
  - Q27: normalised-title index [G-083];
  - Q28: upgrading text links to MBIDs [G-084];
  - Q3: opt-in forwarding per import [G-080];
  - Q18: thresholds tuned on the real history [G-081];
  - Q20: the "listened but not owned" want list [G-082];
  - the resolver misses of research/11 ("feat." credits, the Ghost case) [G-085].
- **Docs:** fixed in session 012: MIRROR.md and API-FINISH.md now say the flat `/api/library/{albums,artists,tracks}` routes stay (session 008); the rules above follow `capped.sh` and the phase-end gate; B0's survey is `research/13-discovery.md` (research/11 is taken).
- **Server settings file** (owner, sessions 005 and 007): a bootstrap `chorusd.toml` with flags overriding it [G-013]. The Last.fm installation key, created by the owner [G-087].
- **Later, with phase D:** an alert model for the apps (a paused Last.fm, an account needing credentials) [G-033]; the scrobble UI [G-086].

## Phase B: discovery on the server (M8's stream tier, pulled forward; about 6–8 sessions)
Designed in session 013: the survey is [research/13](research/13-discovery.md), the design
[design/DISCOVERY.md](design/DISCOVERY.md). **Built after the debt step** (the owner's order
above). The owner's answers it applies (2026-12-11):
- **purpose:** all four (replace Spotify for unowned songs, find new music, fill holes, play
  captures);
- **sources:** YouTube/YouTube Music, SoundCloud, Bandcamp; Spotify as metadata only, from the
  Anna's Archive scrape. Remote queries of that dataset were measured **not viable**, so
  popularity ≥ 1 is imported, prepared outside chorus by a one-off script;
- **no charts:** real discovery (our own recommender, the artist graph, release radar, human
  curation), plus the ListenBrainz personalised playlists imported like tuna's F8;
- **the stream cache** is a config (default 25 GB, pins outside the cap); **owning a song**
  downloads it into the normal library;
- **Subsonic** remote results opt-in per device; **no YouTube Music account**;
- **yt-dlp/ytmusicapi** updated automatically, with a canary test and a rollback;
- **ranking:** catalogue-only greyed, owned first on ties; listened-not-owned streams are looked
  up on play; remote `.m3u8` entries are the provider URL + `remote=` on the chorus line;
- **search quality must beat the 75–80 % of the earlier corpus work** (target: top-1 ≥ 90 %),
  checked by live runs by hand whose recorded answers the gate replays.

Each step is done only with server + native API + client-core + TUI (Subsonic where it applies):

| Step | What | Gaps |
|---|---|---|
| B0 ✅ | Survey and design | G-142 |
| B1 | The `chorus-extract` sidecar, the `StreamProvider` trait, YouTube Music + YouTube; updates with canary and rollback; provider health | G-160, G-161, G-162, G-189 |
| B2 | Bandcamp and SoundCloud | G-163, G-164 |
| B3 | Signed hits, materialising, remote streaming, remote entries in playlist files | G-165, G-166, G-178, G-007 |
| B4 | The stream cache | G-167 |
| B5 | Merged search and ranking; **the search-quality work item and corpus**; Subsonic opt-in | G-169, G-170, G-171, G-179 |
| B6 | The catalogue: preparation script, import, links | G-172, G-173 |
| B7 | Spotify CSV → playlist | G-174 |
| B8 | Owning: requests, download into the library | G-168, G-175, G-035 |
| B9 | Fill holes, listened-not-owned | G-176, G-177, G-082 |
| B10 | LB personalised playlists, the artist graph, release radar | G-180, G-181, G-182 |
| B11 | The recommender, human curation feeds, Discover home | G-183, G-184, G-186 |
| B12 | Atlas captures | G-185 |

Out of phase B: the web views [G-187] (phase D), a YouTube Music account [G-188], audio-content
similarity with radio [G-036], acquiring proper copies (M5, G-035).

**Done when:** a search from the API finds a song on all three services next to the owned
library; playing one caches it; it goes into a playlist next to an owned song and the playlist
file has both; the search corpus meets its target in the gate; Discover home shows at least four
sources, every item with its reason.

## Phase C: the TUI, the first client with discovery (rest of M3; about 5–7 sessions)
- **C1:** the offline manager in client-core (pins decide only which *audio* is stored; the catalogue is always full).
- **C2 ✅ (session 012):** synced lyrics on the server, pulled forward from M4 ([design/LYRICS.md](design/LYRICS.md)): `.lrc` sidecars and embedded tags read by the scan, LRCLIB for the rest (on by default, `--lrclib false`), `GET /api/library/recordings/{id}/lyrics`, OpenSubsonic `getLyricsBySongId` + `getLyrics`, client-core's cache and "current line"; several versions per song (original, translation, romanised). Musixmatch/Genius and the rest: G-093–G-097.
- **Started early (session 010):** a first slice (app frame, login, library from the mirror, playback and queue, placeholders for Discover, lyrics and art, `docs/scripts/tui-demo.sh`) is built in parallel with A7, so the owner can try it before phase B.
- **C3: TUI screens at tuna parity** (the owner switches only when all four exist):
  - library + queue + transport + MPRIS;
  - cover art + accent colour;
  - synced lyrics;
  - the visualiser.

  tuna's keys are the defaults, plus `f`/`F` love/hate and `d` for the Connect device picker.
- **C4:** discovery in the TUI: one search across the owned library and the streams, playlists, and the review count in the status bar.
- **C5: the first deploy** (only with the owner's yes), following DEPLOY.md:
  - a full scan of the real library on homeserver;
  - the owner's LB/Last.fm history imported;
  - a Symfonium/Feishin smoke test;
  - a backup of the DB + `server.key`.

  **From the first deploy on, migrations are permanent:** we only add `0002_…`, and never edit an applied one.
- **Done when:** the owner uses the TUI with the deployed server instead of Jellyfin on the desktop for a week, and notes what's missing.

## Phase D: the web (M6; about 5–7 sessions)
- **D1 first: a minimal phone client** (the owner's choice: pulled earlier instead of waiting for M11). It is the web player as an installable PWA, phone layout first:
  - library, queue, playback and discovery search;
  - playlists and love/hate;
  - lock-screen controls (Media Session API);
  - listens sent like any client's.

  Offline audio is best-effort; the native app (M11) remains the real phone client.
- The web player and full web UI:
  - discovery and playlists;
  - **the review inbox** (quiet, batch decisions with the evidence);
  - settings ("show hidden songs", sinks, exclusions);
  - stats/Wrapped.
- **Done when:** the owner can do everything Jellyfin's web UI did for them, plus review merges.

## Phase E: clean and complete (M4 + M5; the owner's priority #1, so as early as possible after D)
- **M4: metadata.**
  - **Data:** MusicBrainz matching for releases, recordings and works (works feed covers and versions); credit roles; the genre taxonomy seeded from MusicBrainz's list; community tags; lyrics translations.
  - **Fingerprints:** a `Fingerprinter` adapter (`fpcalc`, later rusty-chromaprint). The owner needs an AcoustID user key from 2027-01-01.
- **M5: acquire and organise** (designed from scratch, as decided): the tagger "at least as good as Picard" with the owner's requirements [G-134], the library reorganisation [G-135] (the writer, the renamer and the reorganiser designed in [design/TAGS-AND-RENAMER.md](design/TAGS-AND-RENAMER.md): G-190–G-195, G-197–G-199), and **the learned confidence scorer**:
  1. Labels come from the MusicBrainz dump (downloaded and processed once on the laptop at low priority, then deleted), synthetic transcodes and the owner's review decisions. A hand-labelled **holdout** set from the real library is never trained on.
  2. A calibrated logistic regression or boosted trees, running on CPU inside chorusd.
  3. ~~Automatic tag writes switch on only at a threshold with zero wrong merges on the holdout set~~. **Tag writes are manual only** (owner, 2026-12-11): the scorer's confident results become proposed tag changes in the review inbox, and a person applies them through the tag writer ([design/TAGS-AND-RENAMER.md](design/TAGS-AND-RENAMER.md)). The threshold with zero wrong merges on the holdout set still decides which *library merges* happen automatically. The measured accuracy goes into the docs.
  4. Messy filenames ([research/10](research/10-organiser-models.md)): rules → a small multilingual tagger trained on synthetic filenames from the MusicBrainz dump (ONNX inside chorusd, milliseconds per file) → Qwen3.5-2B in a separate `llama-server` on homeserver only for low-confidence files. A `llama-bench` and a 30-file quality test on homeserver first (with the owner's yes).
- **Done when:** the real library has no duplicate artists or albums the scorer is sure of, the inbox holds only real doubts, and like-to-own fetches proper copies.

## Phase F onwards (from PLAN §10, unchanged in order)
- M7: Atlas capture plugin.
- M9: radio and recommendations (respecting the shuffle/radio exclusions).
- M10: release radar.
- **M11: the native Android app.** No stopgap: the owner waits for our own app.
- M12: desktop (Tauri) and casting.
- M13: CD playback and verified ripping.
- M14: optional extras.
- **At the very end:** video playback for the Blu-ray concerts [G-141]. Their chapters map to album tracks, and the schema is prepared for it from Phase A.

## Decisions still open (asked when their phase starts)
- Phase A: none.
- **Answered (2026-12-09):** keep the order A → B → C → D → E; deploy after phase C; a minimal PWA phone client as D1.
- Phase B: answered (2026-12-11; DISCOVERY.md §Questions). Its remaining questions (like vs own, the downloads folder, provider preference, the quality target, the catalogue tier, accounts, curation feeds, adventurousness, LB playlist retention, rollback alerts) have defaults in DISCOVERY.md §19.
- Phase E: the homeserver benchmark of the local LLM (research/10 §7); the AcoustID key; whether to use the Anna's Archive scrape of Spotify's metadata (raised by the owner; see below).
- M2 leftovers: SCROBBLES.md questions 21, 27 and 28; the perf budgets; the Last.fm API account.

## The Spotify metadata scrape (raised 2026-12-09; for phase B decided 2026-12-11)
**Phase B (owner, 2026-12-11):** used as metadata only, imported locally (popularity ≥ 1, prepared outside chorus); remote queries measured not viable (research/13 §6). Design: DISCOVERY.md §8. The training use below (M5) is still the owner's call.

The owner pointed out that Anna's Archive published a scrape of Spotify's catalogue metadata: very large, and close to complete. Two uses, with different risks (not legal advice):
- **As training data for the learned scorer (M5): a grey area, and small in practice.**
  - Training on scraped data is legally unsettled, not clearly forbidden.
  - Facts such as titles, durations and ISRCs aren't copyrightable in the US. The EU has a database right, and a text-and-data-mining exception that rights holders can opt out of.
  - The trained scorer is a few dozen to a few thousand weights over similarity features: it contains no Spotify records and can't reproduce any.
  - What it adds: positive and negative pairs (the same ISRC across releases, versions, remasters) far beyond what MusicBrainz covers, which matters for the scorer's accuracy on music MusicBrainz lacks.
  - Owner's call. If yes: the owner fetches it; we extract the training pairs locally, low priority, and keep only the pairs, as with the MusicBrainz dump; the provenance of the weights goes in the docs.
- **As a lookup source at runtime (ISRCs, Spotify ids, popularity): riskier.**
  - That would ship or query Spotify's records themselves.
  - If used at all: optional, owner-supplied, local-only, off by default, and evidence, never identity.
- **Already done by others (searched 2026-12-09):**
  - **The facts:** about 256M tracks and 186M unique ISRCs, against about 5M ISRCs in MusicBrainz. The core is a SQLite database with tracks, albums (UPC), artists (genres, popularity) and audio features.
  - **Repackaged on Kaggle:** the full metadata (`lordpatil/spotify-metadata-by-annas-archive`) and an enriched top-10k set. These may be easier to fetch than the torrents.
  - **No trained music-matching model or ISRC↔MusicBrainz mapping built on it was found**, so the scorer would still be ours to train.
  - **Legal context:** Spotify sued, and court orders in January 2026 took down several Anna's Archive domains.
- **The Kaggle copy, measured on 2026-12-09** (Kaggle's public API, `lordpatil/spotify-metadata-by-annas-archive`):
  - The uploader labels it "Apache 2.0", which says nothing about the rights to the underlying data.
  - 190 GB in total, as separate Parquet files that can be downloaded one by one, so the whole set is never needed.
  - **The music core is about 31 GB:** `tracks` 23.8, `albums` 4.6, `track_artists` 1.75, `artist_albums` 0.67, `artists` 0.65, `artist_genres` 0.01.
  - Skip: audio features (14 GB), playlists (18.6 GB), the file list (52.9 GB), podcasts and audiobooks (70 GB).
- **"On the fly" (owner's question, 2026-12-09):**
  - Kaggle has no row-level query API: you download files, which needs the owner's Kaggle API token.
  - For **training**, one file at a time is streamed through the extractor and deleted, so the full copy is never kept.
  - For **runtime lookups** (ISRC → names, the album's UPC, popularity), remote Parquet can't answer "find this ISRC" without reading most of the file. That needs a local, indexed, trimmed copy (estimated 10–15 GB of SQLite) on homeserver, optional and off by default.
  - The laptop has 51 GB free, so extraction goes one file at a time.
- **The owner's position on non-commercial licences (2026-12-09):** chorus isn't commercial, and a model doesn't have to be AGPL.
  - **Agreed for the owner's own use:** non-commercial models (MERT, the Jina reranker) and data may be used.
  - **The condition that keeps chorus clean:** they are optional, fetched by the user, never bundled or required, and noted in CREDITS. A model file loaded as data at runtime isn't part of the AGPL program, so it doesn't need to be AGPL.
  - The defaults stay permissive, so chorus works for anyone who deploys it.
- Either way, **MusicBrainz stays the base:** open (CC0), with stable ids that the Picard-tagged files already carry. The dump is very large and the laptop's disk is already tight.

_Written in session-005 — 2026-12-09._
_Updated in session-006 — 2026-12-09 (A6: the curation API)._
_Updated in session-006 — 2026-12-09 (A5 done)._
_Updated in session-007 — 2026-12-09 (status per milestone; the owner's close-out order)._
_Updated in session-008 — 2026-12-10 (mirror redesigned)._

_Updated in session-008 — 2026-12-10 (A6 closed; schema-first order)._
_Updated in session-010 — 2026-12-10 (A6 and the schema phase done; A7 started; TUI started early)._
_Updated in session-010 — 2026-12-10 (close-out list from the decisions audit)._
_Updated in session-012 — 2026-12-10 (gap ids from GAPS.md; build rules; B0 file name)._
_Updated in session-012 — 2026-12-10 (C2 synced lyrics built)._
_Updated in session-012 — 2026-12-11 (owner-request audit: the owner's new order, vanilla parity, G-134, G-141, G-142)._
_Updated in session-013 — 2026-12-11 (shuffle design linked; owner's answers in SHUFFLE.md)._
_Updated in session-013 — 2026-12-11 (writing to the library: manual tag writes, the renamer and reorganiser design, the playlist write toggle)._
_Updated in session-013 — 2026-12-11 (phase B designed: research/13, DISCOVERY.md, B0–B12, G-160–G-189)._
