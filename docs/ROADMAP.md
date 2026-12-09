# chorus: the working roadmap (after session 005's decisions)

[PLAN.md](PLAN.md) says *what* chorus is and lists the milestones. This file says **in which order we build it from here, what each phase ends with, and how we know it's done**. It folds in every decision of session 005 ([memory/decisions_owner.md](memory/decisions_owner.md)): the reordered milestones, the base schema scope, the organiser AI, and the build limits.

**Rules that apply to every phase:**
- Every step ends with a green gate (`bash docs/scripts/gate.sh`) and a commit, then `update-history.sh` and the session log.
- **Builds: 4 jobs (`~/.cargo/config.toml`), `nice -n 19`, output to a log file.** Never raise `-j` while the owner is working: 16 jobs got cargo OOM-killed on 13 GB.
- Prior art first: each phase that builds something new starts with a short survey in `docs/research/`.
- Test against the real library (research/08 numbers), and add regression tests from real strings.
- Nothing is deployed, pushed or written to the owner's files without an explicit yes.

## Where we are (2026-12-09)
- **M0** is done. **M1** is done except the M1 wrap-up: the 100k-track perf harness and merging native pairing + the IdP device flow.
- **M2** (scrobbles) core is done. Left: `/api/sinks` + the settings page (M6), the Last.fm API account, SCROBBLES.md questions 21, 27 and 28, and the perf budgets (PERF.md, the owner decides).
- **M3:** client-core is built (API client, mirror, sync, player actor, outbox, queue sync, Connect, and the audio engine with symphonia + libopus + cpal, hardened in `fd62831`). Left: the offline manager, the `chorus-wire` crate, and the TUI screens.
- **Base schema:** the design is final ([REFACTOR-base-schema.md](REFACTOR-base-schema.md)), every question is answered, and the prior art is written up ([research/09](research/09-identity-prior-art.md)). The scorer hooks are in.
- **The deploy is on hold** until the base schema lands (the owner's call).
- **Running:** the survey of local AI models for the N100 (16 GB). It becomes `docs/research/10-organiser-models.md`.
- **Leftover:** the worktree `worktree-agent-ad02b6bd…` holds the symphonia-opus evaluation (`2455612`). The owner chose libopus only, and research/07 §5b already records the result, so that branch can be deleted (once the owner says yes).

## Phase A: the base schema (next; about 4–6 sessions)
The order of [REFACTOR-base-schema.md §14](REFACTOR-base-schema.md), each step with its own tests:

| Step | What | Done when |
|---|---|---|
| A1 | **Names and credits** in chorus-domain/services: `name_key` (NFKC, case fold, `&`→and, keep marks, drop "the" for artists), sort keys with the romanised name, the credit splitter (multi-value tags → strong separators → weak separators only for known artists), **every value** of multi-value tags read (`text()` reads only the first today) | Regression tests from research/09 C5's real strings pass: `Black Country, New Road` stays one artist; "A; B" splits; King Gizzard variants share one key |
| A2 | **The new `0001`** (store layer only): every table of §3–§12, including the per-user tables, playlists, genres, lyrics, `event`/`redirect`/`review_item`/`match_label`, scrobbles re-pointed. Old migrations 0001–0006 are folded in. Store tests rewritten, `.sqlx` regenerated | `cargo test -p chorus-store` green; the schema doc matches the SQL |
| A3 | **The scanner on the new model:** library roots + provenance, `file` + `file_tags` history (every version ever seen), copies with segments (CUE parsing), grouping into release groups by evidence (never by a unique tag key), ISRC/MBID evidence, the journal + redirects, review items for doubtful merges | The real-library scan meets research/08's goals: the 12 ISRC-split pairs merge, the 12 edition groups are grouped, `release_group` has rows, all 368 Originals files have a provenance, King Gizzard is one artist |
| A4 | **Scrobbles, likes, stars, ratings and exclusions** on the new targets (`play` → copy + recording; merges move rows, never cascade-delete) | The M2 e2e tests are green; an LB/Last.fm import gives the same counts as before |
| A5 | **Playlists:** store, API, `Playlists/<user>/<folders>/` as M3U8 + XSPF (atomic writes, hash-based detection of outside edits, two-way), import of the existing ones where they are; entries point at recordings, unmatched entries are kept | A round trip DB → files → edit outside → rescan keeps every entry and the order |
| A6 | **API:** the `chorus-wire` crate (DTOs shared with client-core, `openapi.json` byte-identical first, then blessed with the new shapes), uuids in the API, redirects served for merged ids, hidden songs never sent to Subsonic apps, the client mirror on uuids | The OpenAPI test and the TS client are regenerated; client-core tests pass against the new server |
| A7 | **Docs:** STORE.md, IDENTITY.md (marked implemented, the corrections of §13), ARCHITECTURE.md, INDEX.md; **M1 wrap-up:** the perf harness at 100k tracks on the new schema | Perf numbers recorded in PERF.md; budgets proposed for the owner |

**Then the first deploy** (only with the owner's yes), following [DEPLOY.md](DEPLOY.md):
- a full scan of the real library on homeserver;
- the owner's LB/Last.fm history imported;
- Symfonium/Feishin smoke test;
- backup of the DB + `server.key`.

**From the first deploy on, migrations are permanent:** we only add `0002_…`, and never edit an applied one.

## Phase B: discovery on the server (M8's stream tier, pulled forward; about 4–6 sessions)
- **B0: survey** (`docs/research/11-discovery.md`):
  - how YouTube Music, Bandcamp and SoundCloud can be searched and streamed (yt-dlp, ytmusicapi-style APIs, the providers' own APIs), and how stable each route is;
  - prior art: Harmony, Feishin's and Navidrome's plugin designs, Spotube, and the earlier ytm corpus work.
- **B1: provider adapters** behind one `StreamProvider` trait: search, resolve a stream URL, metadata. Each provider is isolated, so when one breaks, nothing else does.
- **B2: merged ranking:**
  - one result list across providers and the owned library, using the same `name_key` + scorer features as identity;
  - an owned copy always ranks first;
  - the ytm corpus score goes in the gate (≥ 75/80 %).
- **B3: remote copies in the schema:**
  - a result the user plays or adds becomes a `recording` with a `copy(kind = remote)`;
  - it can go into playlists, be liked, and count in stats;
  - when a local file of the same song appears later, it is merged by evidence.
- **B4: the stream cache:**
  - everything played is cached in a size-capped cache;
  - liked and playlisted songs are pinned;
  - `copy(kind = cached)`.
- **B5: like-to-own:** liking a streamed song queues a request for a proper copy. This is only the queue for now; acquiring the copy comes in M5.

**Done when:** a search from the API finds a song on all three services next to the owned library; playing one caches it; it goes into a playlist next to an owned song and the playlist file has both.

## Phase C: the TUI, the first client with discovery (rest of M3; about 5–7 sessions)
- **C1:** the offline manager in client-core (pins decide only which *audio* is stored; the catalogue is always full).
- **C2:** synced lyrics on the server, pulled forward from M4: LRCLIB first; the schema allows several versions per song (original, translation, romanised).
- **C3: TUI screens at tuna parity** (the owner switches only when all four exist):
  - library + queue + transport + MPRIS;
  - cover art + accent colour;
  - synced lyrics;
  - the visualiser.

  tuna's keys are the defaults, plus `f`/`F` love/hate and `d` for the Connect device picker.
- **C4:** discovery in the TUI: one search across the owned library and the streams, playlists, and the review count in the status bar.
- **Done when:** the owner uses the TUI with the deployed server instead of Jellyfin on the desktop for a week, and notes what's missing.

## Phase D: the web (M6; about 5–7 sessions)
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
- **M5: acquire and organise** (designed from scratch, as decided), with **the learned confidence scorer**:
  1. Labels come from the MusicBrainz dump (downloaded and processed once on the laptop at low priority, then deleted), synthetic transcodes and the owner's review decisions. A hand-labelled **holdout** set from the real library is never trained on.
  2. A calibrated logistic regression or boosted trees, running on CPU inside chorusd.
  3. **Automatic tag writes switch on only at a threshold with zero wrong merges on the holdout set**, including Originals (with undo through the tag history). The measured accuracy goes into the docs.
  4. Messy filenames: rules first; a local model only if research/10 shows the N100 can run one usefully.
- **Done when:** the real library has no duplicate artists or albums the scorer is sure of, the inbox holds only real doubts, and like-to-own fetches proper copies.

## Phase F onwards (from PLAN §10, unchanged in order)
- M7: Atlas capture plugin.
- M9: radio and recommendations (respecting the shuffle/radio exclusions).
- M10: release radar.
- **M11: the native Android app.** No stopgap: the owner waits for our own app.
- M12: desktop (Tauri) and casting.
- M13: CD playback and verified ripping.
- M14: optional extras.
- **At the very end:** video playback for the Blu-ray concerts. Their chapters map to album tracks, and the schema is prepared for it from Phase A.

## Decisions still open (asked when their phase starts)
- Phase A: none.
- First deploy: when exactly, and whether Subsonic apps (Symfonium) bridge the phone until M11. The owner said no stopgap *app of ours*; a third-party Subsonic app is a separate question.
- Phase B: which providers' ToS/fragility trade-offs are acceptable; cache size.
- Phase E: the local LLM (after research/10); the AcoustID key.
- M2 leftovers: SCROBBLES.md questions 21, 27 and 28; the perf budgets; the Last.fm API account.

_Written in [session-005](memory/sessions/session-005-2026-12-09.md) — 2026-12-09._
