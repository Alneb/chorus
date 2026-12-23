# Metadata: the brain every piece of data passes through (MD0)

**Status:** design (MD0), written 2026-12-11 on the `metadata` branch from main `f86e23e`, after a
review of the code on three branches: main, `catalogue` (`f9c3840`) and `discovery` (`b7d17a8`).
Nothing in this document is built yet unless a section says "today" or "built". It is the plan
for the metadata track ([the old roadmap](../history/roadmap-2026-12-11-to-12-22.md) §0: MD0 → MD8), and the work items carry gap ids
(§18). The questions this design can't settle alone are in §17, each with a recommended default.

## The owner's words, and the decisions this design starts from
- **What metadata is** (owner, 2026-12-11, verbatim): "metadata i mean all sources,
  normalization, rules heuristics the whole brain of our app its really important everything
  will go though it, discovery, external providers imports etc". So this is not only the
  enrichment steps MD1–MD8: it is **the one layer every piece of data passes through**, from the
  scanner to a ListenBrainz import to a YouTube search row.
- **The goal** (owner, 2026-12-11): "The goal is to merge sources, and data from different
  sources, and for the clients to make it easy to explore the sources as well, to both correct
  errors and just explore." Every value shows where it came from.
- **Files:** nothing is written into files before MD8, and then only by hand (owner,
  2026-12-11: the tag writer is manual only, through the API and the UI; the scorer proposes, a
  person applies). The database can change automatically when sure, with undo (owner, session
  005: "automatic merges when sure, with undo").
- **Source of truth** (owner, session 005): "originally the files, but if the DB has more
  information that in principle should not contradict the files, then the DB". Contradictions
  are handled explicitly, never silently.
- **One general metadata-lookup API** (owner, 2026-12-11, catalogue scope): matching rules
  (what counts as a match, band-member credits, ISRC fallbacks, review queues) belong to a
  general lookup API over MusicBrainz, Spotify and other sources, "designed later with general
  rules"; the catalogue's ad-hoc matching may be redone then. That API is §6 and §11 [G-300,
  G-303].
- **The catalogue is one metadata source, not its own crate** (owner, 2026-12-11): "this should
  be included later in the metadata crate all together". The catalogue branch is merged into
  `metadata`, not into main (owner, session 016). Default tier **≥ 1** (owner, session 015).
- **Spotify is for metadata and discovery** (owner, 2026-12-11); playback stays on owned files and
  streams. No Spotify API (no Premium): the scraped dataset, prepared outside chorus.
- **Discovery and metadata enhance each other** (owner, session 016): "Discovery needs to use
  metadata as well and vice versa". §8 is that two-way contract.
- **Aliases:** YouTube channel names do NOT feed the alias book, not even official channels;
  aliases come from MusicBrainz, the catalogue and our other metadata (owner, session 016).
  "Combine all of our knowledge" (owner, session 015).
- **Length tolerance:** streaming max(6 s, 2.5 %), owning max(3 s, 1 %) (owner, sessions 015 and
  016). The library's own automatic merge rule stays "within 2 s" (owner, session 006) unless §17
  Q6 changes it.
- **Video-sourced songs:** from any uploader for streaming; for own copies only when the user
  explicitly confirms that one (owner, session 016). Fan uploads need the same strict match as
  official rows (owner, session 015).
- **Fingerprints:** AcoustID/Chromaprint first; SongRec (Shazam's signature, GPL-3.0) as an
  optional, opt-in, rate-limited complement (owner, session 014). The AcoustID key is a server
  secret file, never printed or committed, never in the database (owner, session 014).
- **External services live on the server** (owner, session 013): the server holds every key and
  makes every provider call; clients get on-demand routes so they are never limited to what a
  background sweep has reached.
- **Genres:** every source kept apart, plus one curated taxonomy (owner, session 005).
- **Names:** album and track pages show the name printed on that release; artist pages show one
  main name, MusicBrainz's unless the owner set their own; every spelling stays searchable;
  other scripts show the original with the romanised name as a hint (owner, session 005).
- **Prior art first, reuse with credit** (owner, session 004); non-commercial data is fine as an
  optional, user-fetched extra (owner, session 005).

## Contents
1. [Goals, non-goals, success measures](#1-goals-non-goals-success-measures)
2. [The brain: one pipeline for every inflow](#2-the-brain-one-pipeline-for-every-inflow)
3. [Inventory: where metadata logic lives today](#3-inventory-where-metadata-logic-lives-today)
4. [The crate: `chorus-metadata`](#4-the-crate-chorus-metadata)
5. [The model: observations, claims, sources, consensus](#5-the-model-observations-claims-sources-consensus)
6. [The rules: one judge, many purposes](#6-the-rules-one-judge-many-purposes)
7. [Every inflow as a client of the brain](#7-every-inflow-as-a-client-of-the-brain)
8. [The two-way contract with discovery](#8-the-two-way-contract-with-discovery)
9. [Sources](#9-sources)
10. [Store schema changes](#10-store-schema-changes)
11. [API, client-core, TUI, web: exploring and correcting](#11-api-client-core-tui-web-exploring-and-correcting)
12. [What moves where, and in what order](#12-what-moves-where-and-in-what-order)
13. [The plan: MD1–MD8 in gate-sized steps](#13-the-plan-md1md8-in-gate-sized-steps)
14. [Tests and measurements on the owner's data](#14-tests-and-measurements-on-the-owners-data)
15. [Failure modes](#15-failure-modes)
16. [Prior art](#16-prior-art)
17. [Questions for the owner](#17-questions-for-the-owner)
18. [Registered work items](#18-registered-work-items)

## 1. Goals, non-goals, success measures
**Goals:**
1. **One brain.** Normalisation, parsing, identity resolution, matching and consensus live in
   one crate with one set of rules. Today the same question ("are these two names the same
   artist?", "are these lengths the same recording?") has five or more answers in different
   files (§3); after the consolidation it has one, with named profiles where the owner wants
   different strictness.
2. **Every inflow passes through it:** the scanner, scrobble ingress, history imports, playlist
   imports, discovery's provider rows, external metadata sources, manual edits. Each sends an
   *observation* and gets back normalised facts, an identity decision and its reasons (§7).
3. **Merge sources, keep them apart.** Every value a source states is kept as a *claim* with its
   source and evidence; the value shown is a consensus by a per-field policy, and the owner's
   own corrections always win (§5).
4. **Explorable.** A client can show, for any artist, album, edition or song: each field's value,
   where it came from, what every other source says, and the source's own record; and the owner
   can correct from there (pick another source's value, reject a match, link by hand) (§11).
5. **Explained and undoable.** Every automatic decision carries its evidence, confidence, rule-set
   version and feature vector (the hooks the learned scorer of MD7 needs, already in the schema:
   `event.features`, `review_item.features`, `match_label`); every change is a journal event with
   an exact undo.
6. **Discovery and metadata feed each other** through a typed contract (§8).

**Non-goals:**
- Writing files before MD8. Before then, matches, merges and corrections change the database
  only.
- Running a MusicBrainz mirror for one user (§9, §17 Q10).
- New-release tracking (ListenBrainz fresh releases and MusicBrainz browse are discovery's
  release radar, G-182); the Spotify catalogue is a 2025 snapshot and never a new-release source.
- Transliterating names by guessing **as data** (a reading is shown and searched, never stored or used to match, §Romanised names below): romanised names come from aliases (tags, MusicBrainz, the
  owner), never from an algorithm (`chorus_domain::key` rule, kept).

**Success measures** (measured on the owner's real data, §14):

| Measure | Target |
|---|---|
| Normalisers for "the same name" in the code | 1 module with named forms (today: 7 in Rust and Python, §3.1) |
| Length rules | 1 policy table with named profiles (today: 4 sets of constants, §3.3) |
| Wrong automatic links or merges on the hand-labelled holdout | **0** (the owner's condition for automatic decisions: "the certainty calculator is accurate") |
| Library releases linked to MusicBrainz (auto + accepted reviews) | ≥ 90 % of the releases that exist in MusicBrainz; the rest listed with a reason |
| Every value in the sources view names its source | 100 % (a test walks every field of every DTO) |
| Discovery's search quality with metadata's alias book instead of the eval script's | no drop from the recorded run (Stream top-1 93.4 %, 0 confident-wrong; research/19 on the discovery branch) |
| Listen texts linked to a recording | rises from today's resolver baseline (measured before MD1) |

## 2. The brain: one pipeline for every inflow
```text
 inflows (each a client, §7)                       the brain (chorus-metadata)
 ─────────────────────────────                     ─────────────────────────────────────────────
 scanner (tags, audio facts, path) ──┐
 scrobble ingress (LB /1/, Last.fm,  │   observe ─► normalise ─► candidates ─► judge ─► decide
   Subsonic, /api/plays)             │   (typed      (one        (by ids, then   (features  (merge / link /
 history imports (LB, Last.fm,       │    Observation  module,     keys, then      → policy   review / distinct,
   Maloja, Spotify)                  ├─► with its     named       text, through   per        with evidence,
 playlist imports (M3U8/XSPF/JSPF)   │    Source)      forms)      the alias book) purpose)   confidence, why)
 discovery rows (YTM, YT, SC, BC)    │                                                  │
 external sources (MusicBrainz,      │                                                  ▼
   catalogue, AcoustID, SongRec,     │   claims (per field, per source, with evidence) ─► consensus
   LRCLIB, CAA, LB, Wikidata, …)     │                                                  (field policy;
 manual edits (user claims)  ────────┘                                                   user wins)
                                                                                          │
              ◄──── normalised facts, identities, candidates, Why ──────────────────────  ▼
                                                                    entity rows (materialised values)
                                                                    + journal event + review item
                                                                    + match_label (training data)
```
- **Observe:** every inflow builds a typed `Observation` (what a source says about one thing:
  a file's tags, a listen's text, a provider row, a MusicBrainz release). It names its `Source`
  (one enum, §5.2) and keeps the raw record's reference, so a client can open it later.
- **Normalise:** one module (`normal`) gives every name form the rules need (§6.1): the identity
  key, the match fold, search tokens, sort keys, the title core and version, the split credit,
  partial dates, ISRC/UPC/barcode, durations.
- **Candidates:** exact ids first (MBID, ISRC, UPC, Spotify id, AcoustID, our own uuids), then
  keys (name keys through the alias book), then text search in a source.
- **Judge:** one feature extractor over (observation, candidate), then a **policy per purpose**
  (merging two owned recordings, linking to MusicBrainz, linking a listen, picking a stream,
  picking a file to own…) turns the features into a verdict (§6).
- **Decide and record:** a sure verdict is applied (database only), journaled with its evidence
  and undo; a doubtful one opens a review item in the quiet inbox; every decision a person makes
  becomes a `match_label`.
- **Claims and consensus:** what a linked source says about each field is stored as a claim; the
  entity's shown value is recomputed from the claims by the field's policy; `user_override`
  always wins (§5.4).

## 3. Inventory: where metadata logic lives today
Line numbers are at main `f86e23e` unless a branch is named (`catalogue` = `f9c3840`, `discovery`
= `b7d17a8`). "Fate" says where each piece goes (§12 has the order).

### 3.1 Normalisers: seven answers to "is this the same name?"
| What | Where | Rule | Callers | Fate |
|---|---|---|---|---|
| `NameKey` (identity key) + `sort_key` | `crates/chorus-domain/src/key.rs:31`, `:80` | NFKC + full case fold + NFKC, `&` = "and", apostrophes dropped, punctuation separates, dotted initials joined, artist keys drop a leading "the"; **accents kept** | store `library.rs:536`, `:875`, `edit.rs:590`, `credit_rule.rs`; aliases' `key` column; the catalogue's `name_key` columns | `chorus-metadata::normal`, unchanged rules (the catalogue file depends on them, its `meta.name_key_fixture_sha256` checks them) |
| `listen::normalise` | `crates/chorus-domain/src/listen.rs:341` | = `NameKey::text` as a string | `MessyKey::of` (`listen.rs:316`), resolver `scrobble/resolve.rs:84–95`, LB MSID lookup `chorus-providers/src/listenbrainz.rs:188`, store `library.rs:176` (`key_part`) | becomes `normal::text_key`; already shares the rules |
| `matching::fold` + `detune` | `crates/chorus-domain/src/matching.rs:139`, `:146` | `normalise` + accents dropped; detune cuts "(…)", " - …", "feat." and (artists) everything after ",", "&", "with", "x", "and" | `matching::score` (MusicBrainz listen hits); discovery's `stream_match` imports `fold` | `normal::fold`; `detune` replaced by the title parser + credit splitter (it duplicates `Title::parse` and `split` with a cruder cut list) |
| `chorus-search` `text::fold`/`tokens` | `crates/chorus-search/src/text.rs:28`, `:38` | NFD without marks, lowercase, ligatures expanded (ø, æ, œ, ß, ł, đ, þ, ı), split on non-alphanumerics | the in-memory search index | `normal::tokens` (one fold for search and matching; the ligature table moves into `fold`, which today lacks it: "Mø" folds to "mø" for matching but "mo" for search) |
| `stream_match::text_key` (discovery) | `discovery:crates/chorus-domain/src/stream_match.rs:181` | demojibake (UTF-8 read as Latin-1), Roman movement numbers as digits, middle dots as full stops, `fold`, non-alphanumerics as spaces | the stream scorer, the alias book's keys | `normal::fold` gains demojibake and middle dots; Roman numerals stay a *title* rule (movement numbers), not a name rule |
| client-core `format::sort_key` | `crates/chorus-client-core/src/format.rs:23` | lowercase only | client-side list sorts (`library.rs:321`, `:336`, `:381`) | keeps the server's `sort_key` when present; otherwise `normal::sort_key` (client-core may depend on the pure brain) |
| Python ports | `docs/scripts/listen-merge.py:96` (`norm`: NFKD + casefold, non-Latin kept); `docs/scripts/identity-report.py` (`norm`: ASCII-only, drops "the/thee/a"); `catalogue:docs/scripts/catalogue-prepare.py:141` (`name_key`, a port of `key.rs` checked against `catalogue:crates/chorus-domain/tests/fixtures/name-keys.jsonl`) | three different rules | offline tools | all three checked against one fixture file generated by the Rust tests (G-301); the catalogue port is the model (it already fails the build on a mismatch) |

`lyrics::normalise` (`chorus-domain/src/lyrics.rs:327`) cleans lyric text (line endings, BOM); it
is not a name rule and stays with lyrics.

### 3.2 Parsers
| What | Where | Fate |
|---|---|---|
| Title core + decorations + `RecordingVersion` (remaster is not a version; edition words) | `chorus-domain/src/title.rs:60` (`Title::parse`), `:115` (`mentions_remaster`), `:124` (`album_core`) | `normal::title`; discovery adds `Cover` and `Unknown` versions and "cover" parsing (`discovery:title.rs`, owner-approved, session 014): taken as is |
| Credit splitting (multi-value tags, strong and weak separators, known-artist check, credit rules) | `chorus-domain/src/split.rs:67`, `:95`, `:267`; scanner `chorus-services/src/scanner.rs:653` | `normal::credit`; discovery's `stream_match::credit_parts` (`:340`) and `without_credit_groups` (`:274`) are a second, looser splitter for provider rows: merged into one splitter with a "provider row" mode |
| Release vocabularies, partial dates, medium formats | `chorus-domain/src/release.rs:37`, `:140`, `:167`; scanner `edition_of` `scanner.rs:616` | `normal::release` |
| ISRC, UPC, MBID validation | `chorus-domain/src/id.rs:225`, `:296`, `:332` | stay in chorus-domain (they are identifier types every crate uses) |
| Raw tags, every frame kept | `chorus-services/src/rawtags.rs`; `file_tags` table | stays in the scanner (I/O); the brain reads the stored JSON as the file's observation |
| Tag fields → `TagFacts` (lofty's generic view) | `chorus-services/src/scanner.rs:553` (`read_file`), `:604` (`text`), `:638` (`texts`) | stays in the scanner (I/O); it hands an observation to the brain instead of resolving identity itself |

### 3.3 Judges and scorers: four matchers, four sets of constants
| Judge | Where | Lengths | Thresholds | Used for |
|---|---|---|---|---|
| `identity::judge_recordings`, `judge_groups` | `chorus-domain/src/identity.rs:104`, `:154`; applied by `chorus-store/src/identify.rs:255–331` | merge ≤ 2 s (`SAME_LENGTH_MS`), review ≤ 5 s (`REVIEW_LENGTH_MS`) | fixed confidences 1.0 / 0.99 / 0.9 / 0.7, scorer `rules-v1` | merging owned recordings, grouping editions (scan step 4) |
| `identity::best_match` + generic `RecordingFacts<A>` (catalogue) | `catalogue:crates/chorus-domain/src/identity.rs:85`, `:156`; real-case test `catalogue:crates/chorus-domain/tests/catalogue_link_cases.rs` | the same as above | first merge wins, else the first review | the catalogue's text fallback when an ISRC is missing |
| `matching::score` / `accepted` | `chorus-domain/src/matching.rs:219`, `:272` | grace 3 s, veto 30 s (`LENGTH_GRACE_MS`, `LENGTH_VETO_MS`) | `ACCEPT` 0.85; weights title 0.45, artist 0.30, length 0.15, release 0.10; ListenBrainz edit-distance classes | MusicBrainz hits for unlinked listens (`chorus-services/src/scrobble/musicbrainz.rs`) |
| `stream_match::score_with` / `rank_with` (discovery) | `discovery:crates/chorus-domain/src/stream_match.rs:601`, `:647` | `MatchProfile::length_tolerance_ms` (`:37`): Own max(3 s, 1 %), Stream max(6 s, 2.5 %); exact 3 s, far 10 s, conflict 30 s or 5 % | `AUTO_ACCEPT` 0.92 (no popularity); weights title 0.40, artist 0.30, length 0.25, album 0.05; version conflict × 0.55 | ranking provider rows; the on-play lookup; playlist and CSV imports; captures |
| Resolver v1 (exact text) | `chorus-services/src/scrobble/resolve.rs:84–95` | none | exactly one recording | listens, playlist entries (`playlist_files/sync.rs:525` `match_entry`, `:548` `match_hints`, `:580` `rematch_unmatched`) |
| Listen dedup | `chorus-domain/src/listen.rs:583` (`same_listen`, 30 s window); `docs/scripts/listen-merge.py` (`same_play`, `same_second`, `double_scrobble`, `artists_compatible`, `base_title`) | windows, not lengths | — | listen ingest; the offline merge of the owner's histories |
| LRCLIB's own match | provider side, ±2 s (`chorus-providers/src/lrclib.rs` docs) | ±2 s | — | lyrics |

**Overlap:** all four scorers compare a title core, artists and a length; each re-derives the
features differently (`matching` folds and detunes; `stream_match` parses titles and splits
credits; `identity` compares chorus artist ids or name keys). The weights are close but not equal
(title 0.45 vs 0.40, length 0.15 vs 0.25). §6 replaces them with one feature extractor and one
policy per purpose, keeping each purpose's measured constants.

### 3.4 Source vocabularies: one idea, eight enums
| Enum or CHECK list | Where | Values |
|---|---|---|
| `credit::AliasSource` (precedence by declaration order) | `chorus-domain/src/credit.rs:94`; `artist_alias.source`, `release_alias.source`, `recording_alias.source`, `work_alias.source` | user, musicbrainz, file_tag, provider, scrobble, inferred |
| `catalog::FactSource` | `chorus-domain/src/catalog.rs:43`; `artist_relation.source`, `credit_role.source` | user, musicbrainz, file_tag, provider |
| `external_id.source`, `recording_relation.source` | `0001_schema.sql:1087`, `:970` | user, musicbrainz, file_tag, provider, auto |
| `entity_tag.source` | `0001_schema.sql:1503` | user, musicbrainz, listenbrainz, file_tag, lastfm, discogs, bandcamp, spotify, provider |
| `release_image.source`, `artist_image.source` | `0001_schema.sql:1124`, `:1134` | embedded, folder, musicbrainz, provider, user |
| `lyrics::LyricsSource` | `chorus-domain/src/lyrics.rs:55` | file, embedded, lrclib, musixmatch, genius, netease, qq, user |
| `provider::Provider` / `ProviderRef` | `chorus-domain/src/provider.rs:14`, `:36` | musicbrainz, listenbrainz, lastfm, discogs, deezer, spotify, ytmusic, bandcamp, soundcloud, soulseek, itunes |
| `asset::StreamProvider`; discovery's `stream::ProviderId` | `chorus-domain/src/asset.rs:94`; `discovery:crates/chorus-domain/src/stream.rs:27` | ytmusic, youtube, bandcamp, soundcloud, mixcloud, chorus, cd / the four stream providers |
| discovery's `stream_match::AliasSource` | `discovery:stream_match.rs:423` | musicbrainz, catalogue, library, listens, listenbrainz, **youtube** |

**Problems:** `provider` says "some service" without saying which, so a sources view can't name
it; precedence is spread over declaration orders and SQL; discovery's `AliasSource::YouTube`
(`discovery:stream_match.rs:436`) contradicts the owner's session-016 decision (no channel names
in the alias book) and must go. §5.2 gives one `Source` enum; the narrow enums map onto it with
an exhaustive `From`, so they can stay where a column needs a smaller set.

### 3.5 Provenance as stored today
- **Per row, not per field.** Aliases, relations, roles, external ids, tags, images and lyrics
  carry a `source`. Scalar fields of `release` (date, country, status, barcode…),
  `release_group` (types), `recording` (duration, version, ISRC cache) and `artist` (kind,
  disambiguation, sort name) carry none: their value is whatever the first file said.
- **The owner's corrections** are per field: `user_override` (`0001_schema.sql:1248`), applied on
  every read and recomputation; renames are `user` aliases; credit rules (`credit_rule`).
- **Every tag version** of every file is kept (`file_tags`, `0001_schema.sql:340`), so the file
  source is fully replayable.
- **Decisions** are journal events with typed evidence (`identity::Evidence`, `event.evidence`),
  features, scorer and confidence; review items likewise; `match_label` for training.
- **Lookup caches:** `mb_lookup` (`:927`, per listen text), `lyrics_lookup` (`:1567`, per
  recording and provider): the same shape twice (outcome, when, ask again after).

### 3.6 Alias stores
| Store | Where | Fed by | Fate |
|---|---|---|---|
| `artist_alias` (+ `release_alias`, `recording_alias`, `work_alias`) | schema `:74`, `:168`, `:227`, `:1024` | tags, the owner, (MusicBrainz: not yet, G-235) | the persistent book; MusicBrainz and catalogue aliases added as claims with their source |
| `stream_match::Aliases` (discovery) | `discovery:stream_match.rs:461` | `docs/scripts/search-eval-aliases.py` on the discovery branch (MusicBrainz aliases and band membership for the listening history's artists, LB mapping names) | becomes the brain's in-memory `AliasBook`, built from the persistent book + the catalogue + listen names; relations `Same` and `BandMember` kept (§8.1) |
| Last.fm rename aliases | `listen-merge.py:468` (`aliases`) → `listens-master-*.aliases.json` in the owner's private data folder | Last.fm export renames | an import source of `Same` aliases (source `lastfm`) at import time (MD6) |

### 3.7 Provider clients and sweeps (external sources today)
| Client | Where | Calls | Seam |
|---|---|---|---|
| MusicBrainz | `chorus-providers/src/musicbrainz.rs` (1 req/s gate, `Retry-After`, 503 retry, patient with the limit all its clients share) | recording search, recording by MBID, ISRC lookup | `RecordingLookup` (`chorus-services/src/scrobble/musicbrainz.rs:36`), wired in `chorus-server/src/musicbrainz.rs`; sweep over unlinked listen texts only |
| LRCLIB | `chorus-providers/src/lrclib.rs` | `GET /api/get` | `LyricsLookup` (`chorus-services/src/lyrics_fetch.rs:61`); sweep + on-demand route |
| ListenBrainz | `chorus-providers/src/listenbrainz.rs` | submit, feedback, MSID lookup (text compared with `normalise`) | sinks |
| Last.fm | `chorus-providers/src/lastfm.rs` | scrobble, love (Pro-limited since 2026-12-01, G-234) | sinks |
| Cover art | `chorus-services/src/art.rs` | embedded and folder images, then fetched ones (Cover Art Archive, fanart.tv, Wikidata) | built (G-102) |
| Stream providers (discovery) | `discovery:crates/chorus-providers/src/stream/{innertube,ytmusic,youtube,soundcloud,bandcamp}.rs`, the `chorus-extract` sidecar | search, resolve, album and artist pages | `StreamProvider`; `chorus-services::discover` |
| Catalogue (catalogue) | `catalogue:docs/scripts/catalogue-prepare.py` (builds the file outside chorus), `catalogue-bench.py`, `catalogue-link-cases.py`; format reference `catalogue:docs/design/CATALOGUE.md` | no reader in chorus yet (G-173) | to build inside `chorus-metadata` (§9.2) |
| Eval tools (discovery) | `discovery:crates/chorus-providers/examples/search_eval.rs`, `search_capture.rs`; `discovery:docs/scripts/search-eval-aliases.py`, `search-eval-sample.py` | offline evaluation | stay as tools; `search-eval-aliases.py`'s MusicBrainz alias gathering becomes the MusicBrainz source's artist call (MD1), and the eval reads aliases from chorus once that exists |

### 3.8 What is duplicated, what will conflict, what is reusable
**Duplicated:** the seven normalisers (§3.1); two credit splitters (`split` and
`stream_match::credit_parts`); `detune` vs `Title::parse`; four length rules (§3.3); three
provider enums (`Provider`, `StreamProvider`, `ProviderId`); two lookup caches of one shape
(§3.5); Python re-implementations of the key (three).

**Will conflict if moved now:**
- `chorus-domain/src/title.rs`: discovery adds `Cover`/`Unknown` and the "cover" rule.
- `chorus-domain/src/identity.rs`: the catalogue branch makes `RecordingFacts` generic and adds
  `best_match`.
- `chorus-domain/src/stream_match.rs` and `stream.rs`: exist only on discovery.
- `docs/GAPS.md`, `docs/DISCOVERY.md`, `docs/INDEX.md`, `docs/ROADMAP.md`: edited on all three
  branches (the generated status table always conflicts; regenerate it after a merge).

Moving any of these files on `metadata` before the other branches merge would make every later
merge a hand-resolved conflict. §12 avoids it: **facade first, move last.**

**Reusable as is:** the `NameKey` rules and the catalogue's fixture check; `Title::parse` with
discovery's two versions; `split` with credit rules; `identity`'s owner rules (with `best_match`);
`stream_match`'s measured features and profiles; `why::Why`/`Match` (an explanation is required
by construction); the journal, review inbox, `match_label` and `user_override`; the MusicBrainz
and LRCLIB clients' rate gates; the catalogue file and its access paths (CATALOGUE.md §6: ISRC
0.02 ms, artist-first text 0.49 / 2.4 ms p50/p95 on ≥ 1).

## 4. The crate: `chorus-metadata`
**Two crates (owner, session 016, §17 Q1):** `chorus-metadata` holds the rules (everything
pure below: `normal/`, `model/`, `rules/`, `aliases/`, `consensus/`, `lookup/` and its port
traits); `chorus-metadata-sources` holds the adapters (the `sources/` tree below, one cargo
feature each), so the store, search and client-core depend on the rules alone and never compile
HTTP or the catalogue reader. The layer test (MD1.2) fails if `chorus-metadata` depends on
`chorus-metadata-sources`. The tree below is drawn as one; `sources/` is the second crate.

```text
chorus-metadata
├── normal/      the one normaliser: NameKey, text key, fold, tokens, sort keys; title core and
│                version; credit splitting; dates, release vocabularies; durations (pure)
├── model/       Observation, Claim, Source (re-exported from chorus-domain), FieldId, Evidence,
│                RecordRef (a source's own record: "MusicBrainz release <mbid>") (pure)
├── rules/       Features (one extractor), Purpose, Policy per purpose, LengthProfile, Judgement,
│                the identity rules (merge, group editions), linking to a source, stream picks,
│                listen links; the rule-set version string (pure)
├── aliases/     AliasBook: every spelling and relation from every allowed source (pure)
├── consensus/   field policies; the consensus of a field's claims; disagreement detection (pure)
├── lookup/      the general metadata-lookup API: Query → candidates from every enabled source,
│                judged for a purpose; the port traits below (pure, async traits)
└── sources/     adapters, one feature each (all off by default):
    ├── musicbrainz   (feature "musicbrainz": the web service client, moved from chorus-providers)
    ├── catalogue     (feature "catalogue": the read-only reader of the prepared Spotify file, G-173)
    ├── acoustid      (feature "acoustid": fingerprint lookup; the Fingerprinter port's fpcalc or
    │                  rusty-chromaprint adapter)
    ├── songrec       (feature "songrec": optional, opt-in)
    ├── lrclib        (feature "lrclib": moved from chorus-providers)
    ├── coverart      (feature "coverart": Cover Art Archive; fanart.tv, Wikidata images later in MD2)
    └── …             (Discogs, Deezer, iTunes, Bandcamp metadata, Wikidata in MD6)
```

**Dependency rule** (enforced by `docs/scripts/layers.py` and the crates' `tests/layers.rs`, as
today for adapters):
- `chorus-metadata` depends on `chorus-domain` (ids, entity markers, the stored vocabularies such
  as `RecordingVersion`, `Evidence`, `Source`) and, with features on, on the shared HTTP helpers.
  It never depends on `chorus-store`: it is the brain, not the memory.
- `chorus-store`, `chorus-search`, `chorus-services` and `chorus-client-core` depend on it
  without features (rules only). `chorus-server` turns the source features on and wires the
  adapters, as it wires the MusicBrainz and LRCLIB clients today.
- **Why the stored vocabularies stay in chorus-domain:** `RecordingVersion`, `Evidence`,
  `Verdict`, `Source`, `AliasKind` are wire and schema values that `chorus-wire` and the mirror
  need; chorus-domain is the one crate everything already depends on, and moving them would make
  the wire crate depend on the brain. The *logic* (parsers, normalisers, judges, consensus) moves.

**Ports** (traits in `lookup`, implemented by the adapters, faked in tests):
- `MetadataSource`: `source() -> Source`; `by_id(RecordRef) -> Option<Record>`;
  `candidates(&Query, limit) -> Vec<Record>`; `capabilities()` (which entity kinds, ids and
  fields it can answer). One trait for every source, so the lookup API fans out over them.
- `Fingerprinter`: `fingerprint(path) -> Fingerprint` (fpcalc or rusty-chromaprint, measured in
  MD5); `FingerprintLookup`: AcoustID.
- `RecordStore` (implemented by chorus-services over chorus-store): caches source records and
  lookup outcomes (`source_record`, `lookup_cache`, §10), so adapters never touch the database.

**Why one crate and not more:** the owner asked for it; and the brain's value is that every rule
is in one place. **Why the adapters live here and not in chorus-providers:** each adapter turns a
source's record into claims with that source's quirks (MusicBrainz credits with join phrases,
the catalogue's band-member credits, AcoustID's many-to-many clusters); keeping that next to the
rules that read them keeps the quirks out of every caller. chorus-providers keeps the sinks
(ListenBrainz, Last.fm), the importers and discovery's stream providers: they are not metadata
sources, they are inflows (§7).

## 5. The model: observations, claims, sources, consensus
### 5.1 Observation
What one source says about one thing, at one time, before any decision:
```rust
pub struct Observation {
    pub source: Source,
    pub record: Option<RecordRef>,     // where to open it: a file version, an MB release, a stream row
    pub subject: Subject,              // a recording, release, artist… (by our id when known)
    pub facts: Facts,                  // typed fields: titles, credit parts, ids, dates, lengths, …
    pub observed_at: UnixMs,
}
```
- A file's observation is built from its stored tags (`file_tags`), so it can be rebuilt for any
  past version.
- An observation is never identity on its own; the judge decides what it is about.

### 5.2 Source: one enum
`chorus_domain::source::Source`, a `wire_enum!` (stored names = CHECK values):

| Group | Values | Reliability prior (§5.4) |
|---|---|---|
| Person | `user` | always wins |
| The file | `file_tag`, `file_path` (inferred from the folder), `audio` (measured: duration, fingerprint) | high for what tags hold |
| Curated databases | `musicbrainz`, `discogs`, `wikidata` | high |
| Commercial catalogues | `catalogue` (the Spotify dataset), `deezer`, `itunes`, `bandcamp` (as metadata) | medium |
| Audio identification | `acoustid`, `songrec` | evidence for identity, few fields |
| Listening services | `listenbrainz`, `lastfm`, `scrobble` (a submitted listen's text) | low for facts, good for spellings |
| Streams (evidence) | `ytmusic`, `youtube`, `soundcloud`, `bandcamp_stream` | evidence only: versions, lengths, availability |
| Lyrics and art | `lrclib`, `musixmatch`, `genius`, `netease`, `qq`, `coverart_archive`, `fanart` | their own field only |
| Chorus itself | `inferred` (a rule's guess), `auto` (a rule's decision) | lowest |

Each value has `kind()` (an exhaustive match) and a default prior. The narrow enums of §3.4 get
`From<Narrow> for Source` and `TryFrom<Source>`: a column that allows a subset keeps its CHECK,
and every new source must be placed in every match.

### 5.3 Claim
A claim is one field's value as one source states it, about one of our entities:
`(entity, id, field, value, source, record, evidence, confidence, observed_at, superseded_at)`.
- **Fields are typed** (`FieldId`, an enum per entity kind: `ReleaseField::Date`,
  `RecordingField::Isrc`, `ArtistField::Disambiguation`…), not free strings, so the consensus
  table (§5.4) must cover every field (exhaustive match).
- **Multi-valued fields** (ISRCs, aliases, genres, credit roles, external ids) are a set of
  claims, one per value.
- **A source changing its mind** supersedes its old claim (kept, marked `superseded_at`), so
  "MusicBrainz said X until June" is answerable and an undo can restore it.
- **Claims are rebuildable** from `source_record` (the raw cached records) and `file_tags`; they
  are an index, like the search index, not a primary fact. Only `user` claims are primary (they
  are `user_override` rows today and stay there).

### 5.4 Consensus: who wins, per field
Every field has a `FieldPolicy` (an enum, exhaustively assigned):

| Policy | Rule | Fields (default assignment) |
|---|---|---|
| `Printed` | the file's value wins (what the release printed); other sources are shown, never applied | track title, track credit, release title and credit as printed, track and disc numbers |
| `Canonical` | user > a sure-linked curated database (MusicBrainz) > catalogue > file > inferred | artist main name (owner, session 005: MusicBrainz's unless the owner set one), artist kind, disambiguation, sort name, work titles, relations |
| `FileFirst` | user > file (when present) > MusicBrainz > catalogue > inferred | release date, country, status, primary/secondary types, barcode, label, catalogue number, medium format |
| `Union` | every value kept, each with its sources | ISRCs, aliases, external ids, genres and tags (each source apart, owner), credit roles |
| `Measured` | the audio wins (what we measured); sources are compared to it | a copy's duration, fingerprint, codec facts |
| `Evidence` | never shown as a value; used by the rules | stream rows' lengths, availability, uploader kind |

- **"Files first" honours the owner's source of truth;** `Canonical` covers what the owner
  himself assigned to MusicBrainz (the artist's main name) and what tags rarely hold.
- **A disagreement** (two sources with different values for a `FileFirst` or `Canonical` field,
  after normalisation) is flagged on the field. It is shown in the sources view with both
  values. It opens a review item only when it matters for identity (a release date that would
  split an edition, a different MBID) — the inbox stays quiet (owner, session 005); §17 Q5.
- **Source reliability priors** are constants per `Source::kind()` until MD6/MD7 learn them from
  the owner's decisions (which source's value he picks when they disagree).
- **The owner's corrections win forever:** `user_override` is applied last, as today; the
  sources view shows the overridden value and every source's claim beside it.

## 6. The rules: one judge, many purposes
### 6.1 Normal forms (the one normaliser)
| Form | Rule | Used for |
|---|---|---|
| `NameKey` (artist / text) | as `key.rs` today (accents kept, "the" dropped for artists) | identity lookups, alias keys, the catalogue's `name_key` |
| `fold` | `NameKey` text form, accents dropped, ligatures expanded, demojibake, middle dots as full stops | similarity (matching, stream picks), the alias book's keys |
| `tokens` | `fold` split on non-alphanumerics | the search index and its queries |
| `sort_key` | from the romanised alias when one exists, accents dropped | list order (server and clients) |
| `Title` | core + decorations + `RecordingVersion` (with `Cover`, `Unknown`); Roman movement numbers as digits; "Pt. I" = "Part 1" (CATALOGUE.md §8 found it splits Jethro Tull) | every title comparison |
| `Credit` | the splitter with credit rules; a "provider row" mode for loose credits ("A x B", "A, B & C" on video titles) | every artist comparison |
| `Duration` | milliseconds; seconds-rounded sources marked as such | every length comparison |

A **fixture file** generated by the Rust tests holds every form for a few hundred strings (the
catalogue's 220 name-key cases, discovery's `text_key` cases, the owner's library's hard names:
other scripts, dotted initials, "Thee", accents, mojibake). Every Python port runs against it and
fails on a difference (G-301). Changing a form changes the fixture, and the catalogue file's
`meta.name_key_fixture_sha256` tells whether it must be rebuilt (only `NameKey` affects it).

### 6.2 Features: computed once per pair
`Features` is one struct, filled for (observation, candidate), every field optional:
title core equality and similarity, version agreement (equal / compatible / conflicting, typed),
artist agreement (exact part, through an alias with its relation, contained run, none), length
delta and whether it is inside each profile's tolerance, album/release core agreement, track
position agreement, shared ids (MBID, ISRC, UPC, Spotify id, AcoustID score), source kinds,
popularity prior, remaster word present, both-have-ISRCs-and-differ, same release (two tracks of
one album). It is stored as JSON with every decision (`event.features`, `review_item.features`,
`match_label.features`) and versioned with the rule set.

### 6.3 Purposes and their policies
`Purpose` is an enum; each has one policy (constants named, tests per policy):

| Purpose | Today's judge, kept as its policy | Sure when | Review when |
|---|---|---|---|
| `MergeOwned` (two library recordings) | `identity::judge_recordings` | shared MBID or ISRC; or same artists + core + version within 2 s (with the owner's different-ISRC rule), or within 5 s on an album of one name or beside a lone single | within 5 s on other albums |
| `GroupEditions` | `identity::judge_groups` | shared release-group MBID; or same album artists + core + (shared recordings or edition word); another version without either is another album | two plain equal titles |
| `LinkSource(source)` (a library entity to MusicBrainz, the catalogue, …) | new for releases (MD1); `best_match` for recordings | id match (MBID in tags, ISRC set, UPC), or release alignment (track count, per-track lengths under the Own profile, titles) with no conflict | text-only, one conflict, or several candidates close together |
| `LinkListen` | resolver v1 + `matching::score` | MBID, unique ISRC, exactly one text match; MusicBrainz hit ≥ 0.85 with a good class | — (unlinked keys are listed, not reviewed) |
| `PickStream` (play) | `stream_match`, profile `Stream` | ≥ 0.92 with no conflict | — (the best row plays, marked; a wrong pick is one tap to fix) |
| `PickOwn` (download, own) | `stream_match`, profile `Own` | ≥ 0.92, no conflict, and for a video-sourced row only after the user's explicit confirmation (owner, session 016) | below that |
| `MatchPlaylistEntry` | resolver steps | as `LinkListen` | several recordings for an ISRC (`Ambiguous`) |
| `IdentifyAudio` (tagless files, MD5) | new | fingerprint match to a library copy or AcoustID score ≥ threshold with the MusicBrainz recording's length agreeing | any other hit |

- **Length profiles** live in one table (`rules::LengthProfile`): `Merge` (2 s merge, 5 s review;
  owner, session 006), `Own` (max(3 s, 1 %)), `Stream` (max(6 s, 2.5 %)), `Listen` (3 s grace, 30 s
  veto). Each purpose names its profile; no other code compares lengths.
- **The learned scorer (MD7) replaces a policy's score function, not the features.** A policy
  can switch from rules to the model only after the model has zero wrong sure-decisions on the
  hand-labelled holdout (owner, session 005).
- **Explained by construction:** a `Judgement` cannot be built without its `Why` and evidence
  (`why::Match` today), and the rule-set version is stored with it (`rules-v1` today, bumped
  when a policy changes so training data stays separable).

### 6.4 The general metadata-lookup API (the owner's "general rules")
`lookup::lookup(query: Query, purpose: Purpose, sources: SourceSet) -> Vec<Candidate>`:
- `Query` holds whatever is known: ids, titles, credit, release title, track count and lengths,
  date, a fingerprint; built from an entity, an observation, or typed by a person.
- It fans out to every enabled source's `candidates` (exact ids first, then text), normalises each
  record into an observation, judges it for the purpose, and returns candidates ranked with their
  features, verdict and `Why`, grouped by source.
- It is the one entry point for: MusicBrainz matching (MD1), the catalogue links (G-173),
  discovery's `Wanted` (§8), the listened-not-owned list (G-177), tagless files (MD5), and the
  "find the right release" screen in the clients (§11). It supersedes the catalogue's ad-hoc
  text fallback (`best_match` becomes the `LinkSource(catalogue)` policy for recordings).

## 7. Every inflow as a client of the brain
| Inflow | Today | Sends to the brain | Gets back | Switch step |
|---|---|---|---|---|
| **Scanner** (tags) | `scanner.rs` builds `TagFacts`, store `library.rs` resolves artists/releases by keys, `identify.rs` merges | a file observation (stored tags + audio facts + path) | normalised credit, title core and version, release facts, keys; identity decisions; file claims | MD1.3 (facade), C-day (§12) |
| **Scrobble ingress** (LB `/1/`, Last.fm `/2.0/`, Subsonic, `/api/plays`) | `ListenText`, `MessyKey`, resolver v1 | a listen observation (text, MBIDs, ISRC, duration, origin) | the text key, a link decision with its `Why`, a lookup request when unlinked | MD1.3 |
| **History imports** (LB, Last.fm, Maloja, Spotify) | `chorus-providers/src/import/*` (pure parsers) → the same core as ingress | the same listen observation, source per importer | as above; Last.fm rename aliases as `lastfm` alias claims | MD1.3; aliases MD6 |
| **listen-merge.py** (the owner's master history, outside chorus) | its own `norm` and dedup windows | — (offline tool) | — | checked against the fixture (G-301); a Rust port only if the owner wants it (§17 Q12) |
| **Playlist imports** (M3U8, XSPF, JSPF; re-match sweep) | `playlist_files/sync.rs:525–580` over the resolver | an entry observation (uuid, path, MBID, ISRC, text, length) | `MatchPlaylistEntry` decision | MD1.3 |
| **Discovery** (YTM, YT, SoundCloud, Bandcamp rows) | `stream_match` in chorus-domain (discovery branch) | provider rows as stream observations; the user's picks and confirmations | `Wanted` for a recording/listen/entry, the alias book, catalogue candidates, expected versions and lengths, a `PickStream`/`PickOwn` judgement | §8; C-day |
| **External metadata sources** (MusicBrainz, catalogue, AcoustID, SongRec, LRCLIB, CAA, LB, Wikidata…) | MusicBrainz for listens only; LRCLIB for lyrics | source records (cached) | claims; links; review items | MD1–MD6 |
| **Manual edits** (renames, overrides, credit rules, merges, splits, moves) | `chorus-store/src/edit.rs`, `merge.rs`, `credit_rule.rs` | `user` claims and decisions | the recomputed consensus; labels for MD7 | MD1.4 (claims), unchanged routes |
| **The search index** | `chorus-search` folds on its own | — (a reader) | `tokens`, every alias (romanised included) | C-day |
| **Lyrics and cover lookups** | LRCLIB query built from the recording; art from the scan | a lookup purpose | the canonical query (main artist, title core, album, length) | MD2 (covers), C-day (lyrics) |

## 8. The two-way contract with discovery
### 8.1 Metadata → discovery
| What | Type (in `chorus-metadata`) | Built from |
|---|---|---|
| **What is wanted** | `Wanted { title_core, version, credit_parts, album_core, length_ms, isrc, profile }` for a recording, a listen key or a playlist entry; with an optional second reading from the catalogue (Spotify's exact title, album, artists and length for the ISRC: DISCOVERY §10's "catalogue ISRC evidence") | consensus values + catalogue link |
| **The alias book** | `AliasBook` (today discovery's `stream_match::Aliases`): name ↔ name with `Same` or `BandMember`, each with its sources | `artist_alias` (tags, the owner, MusicBrainz aliases and `credited_as`), MusicBrainz band membership (`artist_relation member_of`), the catalogue's artist names and credits, listen names and the LB mapping. **Never YouTube channel names** (owner, session 016) |
| **Catalogue candidates** | `lookup` with `sources = {catalogue}`: by ISRC, Spotify id, UPC, artist-first text | the catalogue reader (G-173) |
| **Expected versions and lengths** | for a recording: its known versions (MusicBrainz recordings of the same work, the catalogue's tracks by the same artist with the same core and other versions) with their lengths, so a live row isn't taken for the studio song and a 2014 remix isn't taken for the 1999 master | MusicBrainz works and relations (MD3), catalogue |
| **The judge** | `rules::judge(Purpose::PickStream \| PickOwn, wanted, row)` | §6 |

### 8.2 Discovery → metadata
| What | Type | Becomes |
|---|---|---|
| **Stream evidence** | `StreamObservation { provider, stream_ref, kind (song / video / upload / album track), title, artists, album, length_ms, uploader_is_artist, label (Bandcamp), availability (playable / region-blocked / gone, checked_at), video_origin }` | claims of source `ytmusic`/`youtube`/`soundcloud`/`bandcamp_stream` with policy `Evidence`; `external_id(ytmusic, youtube_video, soundcloud, bandcamp)` for a sure match |
| **Found versions** | a sure match's row with another version word or a length outside the profile | a hint: "a live version exists on YouTube Music" on the song page; never a new recording on its own |
| **Lengths** | the row's length for a sure match | compared with ours; a consistent difference across providers is a disagreement flag (a wrongly trimmed file) |
| **Labels** | Bandcamp's label and artist page | `release_label` claims (source `bandcamp`) |
| **Video origin** | the owner first heard it as a video (the eval's `video_sourced` labels; the Layton and Ace Attorney compilations, dr. pez, the Jordan Lake "Tallahassee") | a recording attribute: a video row is a correct answer for it |
| **Decisions** | the user picked another row, confirmed a video-sourced own copy, rejected a pick | `match_label` (purpose `PickStream`/`PickOwn`) for MD7 |

**Rules of the contract:**
- Stream evidence never creates or merges an identity alone (a YouTube title is not a source of
  truth); it can confirm one that ids or curated sources already made.
- Channel names never become aliases.
- Discovery never writes to metadata tables directly: it calls the brain's intake, which applies
  the claim rules.
- Discovery keeps owning the providers, the extractor, search fan-out, caching and streaming;
  metadata owns every comparison and every name rule.

## 9. Sources
Each source is one adapter behind `MetadataSource`, off or on by a server setting, with its rate
gate, its cache (`source_record`, `lookup_cache`) and its licence noted.

### 9.1 MusicBrainz (MD1, MD3, MD4)
- **Calls:** release by MBID (`inc=recordings+artist-credits+isrcs+labels+release-groups+media`),
  release search (artist, release, track count), recording by MBID and by ISRC, release-group
  browse, artist with aliases and relations, work with relations; discid later (CD, M13).
- **Rate:** 1 request a second, one gate shared with the existing listen sweep (one client, one
  gate: two clients would double the rate and break MusicBrainz's rule), `Retry-After` honoured,
  a meaningful User-Agent with the operator's contact (as today).
- **Cost on the owner's library:** about 825 releases; a release lookup by MBID is one request, a
  search then a lookup two: under an hour for a first full pass, then only new or changed
  releases. Cached records are kept and refreshed monthly (`source_record.fetched_at`).
- **Licence:** core data CC0; supplementary data (tags, ratings, annotations) CC BY-NC-SA 3.0 — the
  genres of MD4 come from it, fetched by each instance for its own use (§17 Q8).
- **Code:** the client moves from `chorus-providers/src/musicbrainz.rs` into
  `chorus-metadata::sources::musicbrainz` (MD1.5); `RecordingLookup` becomes a use of
  `MetadataSource`.

### 9.2 The Spotify catalogue (MD1 or MD6, §17 Q2)
- **The file:** prepared outside chorus by `catalogue-prepare.py` (catalogue branch), one SQLite
  file per tier, opened read-only, never backed up, off when absent (CATALOGUE.md).
- **Reader:** `sources::catalogue` implements CATALOGUE.md §6's recommended API: `by_isrc`,
  `by_spotify_id`, `album_by_upc` (+ track list), `candidates(title, artist)` artist-first with the
  FTS fallback for unknown or huge artists, `artist_tracks`, `album_tracks`, `artist_albums`,
  `features`, `images`. Stored references use the Spotify id, never the snapshot's rowid.
- **Gives:** canonical titles, lengths, ISRCs, UPCs, album types and dates, labels, genres
  (artist level), credited roles, images, popularity; evidence for MusicBrainz matching
  (ISRC → title and album) and for discovery.
- **Known caveats it brings** (CATALOGUE.md §7–§8): one recording on many tracks; band-member
  credits (Camel's *Breathless* credits every member: the `BandMember` alias relation and
  "library artists ⊆ catalogue artists" handle it, §17 Q13); "(Pt. I)" vs "(Part 1)"; popularity
  0 for rescued tracks.
- **G-173 is re-homed here** (the owner's decision): no `chorus-catalogue` crate.

### 9.3 AcoustID and Chromaprint (MD5)
**Built (session 017, [FINGERPRINTS](FINGERPRINTS.md), not compiled yet):** checksums, `fpcalc` fingerprints, moved files, AcoustID on demand. The plan as it was:
- `Fingerprinter` port: rusty-chromaprint (MIT, `preset_test2`) or `fpcalc` (Chromaprint,
  LGPL-2.1 as a whole), chosen by measurement (research/09 A3: bit-error rate 0.008–0.014 for
  re-encodes, 0.478 for a different track; bit identity of rusty-chromaprint with fpcalc
  unverified).
- Local matching first (transcode detection, a file moved and retagged at once, G-017; remaster
  vs original measured, G-072); AcoustID lookups only to find MBIDs for tagless or doubtful files.
- **Key:** a server secret file whose path comes from the server config (the owner's file exists;
  never printed, committed or stored in the database). From 2027-01-01 AcoustID also needs a user
  key (research/09 A3).
- AcoustID ids are never identity (many-to-many with recordings).

### 9.4 SongRec (MD5, optional)
SongRec (GPL-3.0-or-later, Rust) computes Shazam's signature and asks Shazam's private endpoint.
It identifies commercial recordings AcoustID lacks. Opt-in, rate-limited, on demand per file
(§17 Q11); its answer is a candidate for `IdentifyAudio`, never a sure decision on its own.

### 9.5 Lyrics and art
- **LRCLIB:** the client moves from `chorus-providers` into `sources::lrclib`; the precedence and
  sweep rules stay as LYRICS.md decided (C-day; no behaviour change).
- **Cover Art Archive** (MD2): by release MBID and release-group MBID; the owner's precedence
  stays (embedded always wins, then the folder image); a fetched cover fills only releases with
  neither, and release-group art serves editions without their own. **fanart.tv** (project key)
  and **Wikidata/Commons** for artist images. **Catalogue images** (Spotify image URLs) as the
  last fallback, fetched through the server's art cache. All shown with their source.

### 9.6 ListenBrainz, Last.fm, Wikidata, Discogs, Deezer, iTunes, Bandcamp (MD4, MD6)
- **ListenBrainz:** community tags and the MBID mapping (listens → recordings) as evidence; similar
  artists belong to discovery (G-181).
- **Last.fm:** tags and corrections; read methods need Pro since 2026-12-01 (G-234), so off unless
  the key works.
- **Wikidata:** artist and work links, biographies via Wikipedia (G-247), images.
- **Discogs** (`discogs.rs`, off without the owner's token): releases, masters and artists, asked for
  only when a person looks something up. Its terms forbid showing an answer more than six hours older
  than its site and keeping one longer than needed, so its records carry no payload (which keeps them
  out of `source_record`), no sweep asks it and nothing it says becomes a claim: only a link a person
  makes stays. The words its terms ask for stand beside it. Its pictures aren't shown. Anything to
  keep has to come from its data dumps (CC0) [G-134].
- **Deezer** (public catalogue,
  carries ISRC), **iTunes Search** (no key, ~20 a minute), **Bandcamp** (labels, tags, credits from
  album pages): the multi-source consensus of G-134.

## 10. Store schema changes
All in `0001_schema.sql` while it still changes in place (until the first deploy; the owner's
rule), with `.sqlx/` regenerated:

| Change | Why |
|---|---|
| `source_record (id, source, kind, external_id, fetched_at, etag, payload BLOB zstd, rule_set)` unique by (source, kind, external_id) | the raw cached record of a source: re-derive claims when rules change without asking again; the "open the source" view |
| `claim (id, entity, entity_id, field, value, source, record_id → source_record or file version, confidence, evidence, observed_at, superseded_at)`; indexes by (entity, entity_id, field) and by record | per-field provenance (§5.3); merges move claims like every other referencing row (the cascade test lists it) |
| `lookup_cache (source, query_key, outcome, record_id, misses, looked_up_at, check_again_at)` | one shape for "asked, answered, ask again after": replaces `mb_lookup` and `lyrics_lookup` (C-day) |
| `source` columns widened to `Source`'s values where a narrow list loses information (`external_id.source`, `artist_relation.source`, `credit_role.source`, image sources) | "provider" says which provider |
| `review_item.kind` gains `metadata_conflict` only if §17 Q5 picks reviews for disagreements (the existing `tag_conflict`, `match_mb`, `identify_file` cover the rest) | — |
| `catalogue_link (recording_id, sp_track_id, method, confidence, features)` as DISCOVERY §3 designed, written by the brain | exact links also as `external_id(spotify)` |

**Measured before deciding the claim volume:** about 2,700 recordings, 825 releases and 600
artists today; with ~10 claimed fields each and ~3 sources, about 120k rows. At the perf
harness's 100k tracks, about 3–4 M rows (a few hundred MB on disk, nothing in RAM). Measured in
MD1.4 with `perf.sh`; if too big, file claims become virtual (read from `file_tags`), §17 Q4.

## 11. API, client-core, TUI, web: exploring and correcting
**Routes** (native API, scope `library` to read, `curate` to change library-wide facts; OpenAPI,
wire DTOs and client-core methods in the same change, the owner's standing rule):

| Route | What |
|---|---|
| `GET /api/library/{kind}/{id}/sources` | per field: the shown value, its policy, the source it came from, every claim (value, source, record link, confidence, observed, superseded), a disagreement flag, the override if any |
| `GET /api/metadata/records/{source}/{external_id}` | a source's own record, normalised for display (a MusicBrainz release with its tracks; a catalogue album with its tracks; a stream row), with a link out (MusicBrainz URL, Spotify URL) |
| `POST /api/metadata/lookup` | the general lookup (§6.4): a query (typed by a person or built from an entity) and a purpose → candidates per source with features and `Why`; on demand (the owner: clients must not be limited to sweeps) |
| `POST /api/library/{kind}/{id}/links` | link to a source record by hand (`user` decision, journaled, undoable) |
| `DELETE /api/library/{kind}/{id}/links/{source}` | "this match is wrong": unlink, block it from coming back, a negative label |
| `PUT /api/library/{kind}/{id}/fields/{field}` with `{from_claim}` | "use this source's value": a `user_override` naming the claim it took (the existing override route gains the optional claim) |
| `GET /api/metadata/sources` | each source: on/off, health, rate state, counts, last sweep |
| review inbox | `match_mb`, `identify_file`, `tag_conflict` items show the candidates with their features, as the existing kinds do |

**Mirror:** the shown values and the source each came from are mirrored (offline browsing shows
where a value came from); the full claim lists and source records are online-only reads (large,
and only needed to explore or correct): §17 Q7.

**TUI** (the owner: "the interesting metadata of the server is all hidden"): the song page (`I`,
G-258) and the album and artist pages gain a **Sources** panel: each field with a source badge;
Enter on a field opens every source's value; keys to use a value, to open the source record, to
unlink a wrong match, and "find the right release" (the lookup screen with the candidates). The
review inbox (G-132) shows metadata items with the same panel.

**Web** [G-305]: the same explorer, plus a side-by-side release comparison: an edition's songs beside
those of every record it is linked to, track by track, and beside a candidate's before it is linked.
Songs stand beside each other by disc and number; other names and lengths more than two seconds
apart stand out. Discogs is left out: what it says is shown with the words its terms ask for.

## 12. What moves where, and in what order
**Principle: facade first, move last.** New code imports the brain from `chorus-metadata` from day
one; the existing rule files stay physically in `chorus-domain` (re-exported by the facade) until
the branches that edit them have merged. Then one commit moves them, and nothing else has to
change, because every caller already imports the facade.

| Step | Branch | What | Conflicts avoided |
|---|---|---|---|
| 1 | `metadata` | merge `catalogue` into `metadata` (owner, session 016) | catalogue only touches `identity.rs`, tests, scripts and docs; main hasn't changed those since the fork |
| 2 | `metadata` | create `chorus-metadata` with `normal`, `rules`, `model`, `aliases`, `consensus`, `lookup` as **facades** (`pub use chorus_domain::key::*`, wrappers over `identity`, `matching`, `title`, `split`) plus the new types (Source, Observation, Claim, Features, Purpose, LengthProfile) | no existing file moves |
| 3 | `metadata` | the fixture (G-301), the schema (G-302), MusicBrainz source and release matching (G-235), the catalogue reader (G-173) | new files only, plus `0001_schema.sql` additions (main may also add; append-only blocks merge cleanly) |
| 4 | `discovery` (by its agent, asked through the lead) | drop `AliasSource::YouTube`; keep `stream_match` where it is | — |
| 5 | main, after the owner's yes to merge `discovery` and `metadata` | merge both into main (whichever is gate-green first; the second merges main first) | — |
| 6 | main or `metadata`, **C-day** (G-306) | `git mv` `key.rs`, `title.rs`, `split.rs`, `identity.rs`, `matching.rs`, `release.rs` (parsers), `stream_match.rs` into `chorus-metadata`; `listen::normalise` and `chorus-search::text` become calls into `normal`; `detune` and `credit_parts` replaced by the one splitter; `mb_lookup` + `lyrics_lookup` → `lookup_cache`; the MusicBrainz and LRCLIB clients into `sources`; the four judges become policies over one `Features` (constants unchanged, tests unchanged: the move must not change one verdict, proven by running every existing judge test and the real-library identity report before and after) | done when no other branch edits these files |
| 7 | `metadata` | MD2–MD8 | — |

**Callers switching (step 2 onward, one commit per area, `cargo check -p` green each time):**
chorus-store (`library.rs`, `identify.rs`, `edit.rs`, `credit_rule.rs`, `scrobble.rs`) →
`chorus_metadata::{normal, rules}`; chorus-services (`scanner.rs`, `scrobble/resolve.rs`,
`scrobble/musicbrainz.rs`, `playlist_files/sync.rs`, `lyrics_fetch.rs`, `art.rs`) → `lookup` and
the facades; chorus-providers (`listenbrainz.rs:188`) and chorus-lb (`listenbrainz.rs:543`) →
`normal`; chorus-search → `normal::tokens` (C-day, as its fold changes slightly: measured on the
search tests and the owner's library before switching); chorus-client-core (`format.rs`) →
`normal::sort_key`.

**Who builds what:** the metadata agent builds steps 1–3, 6, 7 on `metadata`. The discovery agent
keeps `stream_match` and its eval on `discovery`, and from step 3 on may call the brain's
`AliasBook` and catalogue reader only after `metadata` is merged (until then it keeps its own,
minus YouTube names). Neither edits the other's files.

## 13. The plan: MD1–MD8 in gate-sized steps
Each step ends gate-green (`cargo check`/build while working, tests and clippy at the end of each
MD, the owner's rule), committed, with its measurement written down here or in a `REFACTOR-` doc.

### MD1: the brain's skeleton and MusicBrainz matching [G-235, G-300–G-304, G-308, G-173]
| Step | What | Done when |
|---|---|---|
| MD1.1 | merge `catalogue` into `metadata`; resolve docs | gate green; `catalogue_link_cases` passes |
| MD1.2 | `chorus-metadata` crate: facades, `Source` (in chorus-domain) with `From` for the narrow enums, `Observation`, `Claim`, `FieldId`, `FieldPolicy` table, `Features`, `Purpose`, `LengthProfile`, `Judgement`; layer rule in `crates/chorus-metadata/tests/it/layers.rs` (not `layers.py`: that script measures API reach per client) [G-300]. **Done (session 017)** | a test: every `FieldId` has a policy, every `Source` a kind; the layer test fails if store depends on a source feature |
| MD1.3 | the normaliser fixture: Rust generates it; `listen-merge.py`, `identity-report.py`, `catalogue-prepare.py` checked against it in the docs gate [G-301]. **Done (session 017):** `docs/scripts/normal.py` ports the 9 forms; the gate's normaliser stage checks them on 326 strings and its self-test plants a difference | the gate fails on a planted difference |
| MD1.4 | schema: `source_record`, `claim`, `catalogue_link`; file claims written by the scan for the `FileFirst`/`Printed` fields; consensus materialised; measured at 100k with `perf.sh` [G-302]. **Built (session 017):** tables, file claims (about ten a file; unchanged rows kept, changed ones superseded), consensus recomputed on commit for the touched fields, `source_link` with one event per decision, blocked pairs, MBID column filling, `lookup_cache` with weekly back-off; answers kept deflated (`packed.rs`: flate2, not zstd, already in the binary). **Left:** the 100k measurement and the owner-library rescan check | rescan of the owner's library: same entities as before (identity-goals.py unchanged), claims counted |
| MD1.5 | the MusicBrainz source: the client moved behind `MetadataSource`, release/recording/artist calls, one shared gate with the listen sweep, `source_record` cache [G-235]. **Built (session 017):** new crate `chorus-metadata-sources` (feature per source); the client moved from chorus-providers, `records.rs` turns release/recording/artist documents into `Record`s; one client for the listen resolver and the matching. **Left:** a real run (sends album titles out: owner's call, MusicBrainz stays off by default) | mock-server tests; a real run fetches the owner's tagged releases' records |
| MD1.6 | release matching (`LinkSource(musicbrainz)`): MBIDs from tags, then ISRC sets, then search + track alignment under the Own profile; sure → link + claims + consensus; doubtful → `match_mb` review [G-235]. **Built (session 017):** `rules::release` (align, judge, decide: the album is named by the sure records, the edition only when something tells editions apart), `chorus-services::metadata::matching` (MBID, barcode, ISRCs, then text; at most a few records fetched per release), the background sweep and `chorusd metadata match`. **Left:** §14's measures on the owner's library | §14's MusicBrainz measures |
| MD1.7 | the catalogue reader and `catalogue_link` (ISRC, then the `LinkSource(catalogue)` policy, i.e. `best_match`), if §17 Q2 says MD1 [G-173]. **Built (session 017):** `chorus-metadata-sources::catalogue` (read-only; ISRC, Spotify id, UPC, artist-filtered text, FTS5 only as the fallback), `rules::recording` (ISRC, then `best_match` through the alias book), `chorusd metadata link-catalogue` and the background pass with `--catalogue`. **Left:** the 2,062 / 2,078 check on the owner's library | CATALOGUE.md's 2,062 / 2,078 ISRCs linked on the owner's library; the 25 misses classified as there |
| MD1.8 | sources API, wire, client-core methods, `POST /api/metadata/lookup`, link/unlink/use-claim routes [G-303]; TUI Sources panel and lookup screen [G-304]. **MD1.8a built (session 017):** `GET /api/metadata/{kind}/{id}/sources`, `POST …/links`, `DELETE …/links/{source}` (curate), `GET /api/metadata/sources`; wire `chorus_wire::metadata`, client-core `sources.rs`, capability rows. Paths moved from §11's `/api/library/{kind}/…` to `/api/metadata/{kind}/…` with the ratings' kinds (the library segment would overlap the library's own routes); field names, policies, record kinds and link methods travel as their stored names (the wire crate does not depend on chorus-metadata). **MD1.8b built:** `GET /api/metadata/records/{source}/{kind}/{external_id}` (the kept copy while fresh, else asked now; a link to the source's page) and `POST /api/metadata/lookup` (about one of our editions: asked as the sweep asks and every candidate judged, track counts included; or a typed query: candidates unjudged); both answer 409 when no source is wired. **MD1.8c built:** the TUI's Sources popup (`M` on a song, album or artist page, else the selected or playing song; an album page shows its shown edition): each field with its shown source, policy and `≠` on disagreement, claims under it (repeats merged, `×2`), the links; `x` refuses a link, `m` asks MusicBrainz about the edition, Enter links a candidate (render test `sources_popup`). A popup rather than §11's panel: it reuses the popup machinery and keeps the pages short. **Use-a-claim built:** `POST /api/metadata/{kind}/{id}/fields/{field}/use` with `{source, value}` (not §11's `PUT …/fields/{field}`: the path family of the other sources routes, and the claim is named by what it says, since claims have no public id). It checks a current claim of that source says that value, turns it into the field's typed manual edit (`explore::edit_for`; fields without one, such as credits, MBIDs and union fields, are refused with 400) and journals it with the new `Evidence::Claim {source, value}`. It answers the entity's sources afterwards; undo is the history's. In the TUI, Enter on a claim uses it. **Left:** opening a source's record and the sources' status in the TUI (G-304 rest) | parity and capability checks green; TUI render test |
| MD1.9 | `docs/scripts/metadata-report.py`: coverage per source, disagreements per field, auto/review/none, the wrong-link audit on the labelled sample [G-308] | report committed (aggregates only; no private names). **Built (session 017):** the script (claims, coverage, disagreements between and within sources, decisions, links and confidence bands, lifted automatic links from the journal, `--labels` holdout audit with a PASS/FAIL verdict) and `test_metadata_report.py` in the gate (numbers, no names or ids in the output, the policy mirror checked against `consensus.rs`). **Left:** the report itself, on the owner's library after a rescan (no claim-era database on the laptop; `target/exp.db` predates claims) |

### MD2: covers and artist images [G-102]
**Built (session 017, [COVER-ART](COVER-ART.md) §Fetched pictures, [ARTIST-INFO](ARTIST-INFO.md)):** the Cover Art Archive, fanart.tv and Wikidata as picture sources (`PictureSource`), texts and links as claims (the G-247 part of MD3), `LinkMethod::Record` for an item another source names.
Cover Art Archive by release and release group; fanart.tv and Wikidata/Commons artist images;
catalogue images last; precedence unchanged (embedded, folder, then fetched); every image with
its source in the sources view; art cache budget shared. **Measure:** releases without any cover
today vs after; artists with an image.

### MD3: relations, versions, works, same-name artists [G-018, G-019, G-021, G-247]
MusicBrainz artist relations into `artist_relation` (with their dates and attributes); families
computed from shared members; works, `recording_work`, `recording_relation` (edit, remix, live
of the same work: the "same song" view); artist disambiguation and the split of a same-name
artist by MBIDs; artist info (biography via Wikidata/Wikipedia, links). **Measure:** the owner's
own examples (GY!BE ↔ A Silver Mt. Zion through Efrim Menuck; Extremoduro ↔ Robe ↔ Extrechinato
y Tú; the King Crimson 1999 masters vs 2014 mixes as works with two recordings).

### MD4: genres and tags [G-057, G-245]
**Built so far (session 017, [GENRES](GENRES.md)):** file and MusicBrainz genres as claims, `entity_tag` derived from them, browsing everywhere. Left: the other sources [G-330], the tree and curation [G-331].

`entity_tag` from file tags, MusicBrainz (genres and tags), ListenBrainz, the catalogue's artist
genres, Last.fm (if Pro works), Bandcamp tags, each kept apart with its weight; MusicBrainz's genre
list as the curated tree; tag → genre mapping by rules (beets' `lastgenre` canonicalisation idea)
plus `map_genre` reviews; genre browse (native, Subsonic `getGenres`/`getSongsByGenre`, and the
`getRandomSongs` genre filter that answers a clear error until now). **Measure:** songs with a
genre per source; mapping coverage.

### MD5: fingerprints and audio identification [G-017, G-072, G-134 part]
**Part built (session 017):** [FINGERPRINTS](FINGERPRINTS.md). Left: comparing fingerprints, SongRec, the measurements.
The `Fingerprinter` (rusty-chromaprint vs fpcalc measured on the owner's files), fingerprints
stored per copy; local matching (transcodes proven of a master, a file moved and retagged, the
remaster-vs-original measurement); AcoustID lookups for tagless and doubtful files; SongRec on
demand. **Measure:** bit-error rates on known pairs; the tagless files of the library identified.

### MD6: more sources and their consensus [G-134]
Discogs, Deezer, iTunes, Bandcamp metadata, Wikidata ids; Last.fm rename aliases from the
history; consensus with per-source priors learned from the owner's choices; the tagless-song flow
end to end (fingerprint → candidates from every source → review). **Measure:** disagreement rate
per field and source; how often the owner picks each source.

### MD7: the learned scorer [G-229]
Training data: MusicBrainz-dump pairs extracted once (owner, session 005), synthetic transcodes,
every `match_label`; one model per purpose family over the same `Features`; calibrated; a policy
switches to it only with zero wrong sure-decisions on the hand-labelled holdout. **Measure:**
precision/recall per purpose against rules-v1 on the holdout.

### MD8: the tag writer and renamer [G-190–G-199]
As TAGS-AND-RENAMER.md designs it: manual only; `TagPlanSource::Library` fills the plan from the
consensus values (so a MusicBrainz match reaches a file only when the owner writes it); the
"file differs from library" view is the `Printed`/`FileFirst` disagreement of §5.4 seen from the
file's side.

### The discovery contract [G-307]
Built after MD1.7 (needs the alias book from `artist_alias` with MusicBrainz aliases and the
catalogue): `Wanted` builder, `AliasBook`, `StreamObservation` intake, expected versions
(complete after MD3). **Measure:** discovery's search eval with metadata's alias book replacing
the eval script's: no drop from the recorded run.

### C-day: the consolidation [G-306]
Step 6 of §12, after the merges. **Measure:** every existing judge test unchanged; the identity
report on the owner's library byte-identical before and after; search tests unchanged or each
change explained.

## 14. Tests and measurements on the owner's data
The owner's data stays private: aggregates in public docs, names only where the owner allowed
(song and artist names are fine; no paths, user names or server names).

| Data | What it measures |
|---|---|
| The owner's library (the laptop mirror: 2,739 files → 2,731 recordings, 825 releases, 597 artists on 2026-12-08) | MusicBrainz coverage, auto vs review vs none, claims per field, disagreements, rescans unchanged |
| A hand-labelled holdout: 100 releases and 200 recordings, labelled through the review UI and spot-checked by the owner | **zero wrong sure links** (the owner's condition); precision of reviews |
| The owner's listening history (the merged master import in the private data folder) | listen texts linked before and after MD1 (aliases and MusicBrainz data improve the resolver); unlinked keys by cause |
| Discovery's private eval (500 songs from the history, with labels) | the contract: no drop in Stream top-1 (93.4 %) and 0 confident-wrong when metadata's alias book replaces the script's |
| The catalogue's real-case fixture (`catalogue_link_cases`) | the `LinkSource(catalogue)` policy keeps the owner's remaster rule |
| The name fixture (G-301) | every form in Rust and Python agrees |
| Unit tests per policy | each purpose's sure/review/distinct boundaries, written from real cases: Moonchild (different ISRCs, 0.27 s, review without a remaster word), *Red* (388 s vs 375 s, distinct), Cloudbusting (remaster, merge), "Peter Gabriel" (four albums), Camel's band-member credits, Jethro Tull "(Pt. I)", Wet Leg's popularity-0 album |

## 15. Failure modes
| Failure | Guard |
|---|---|
| A wrong automatic link spreads (MusicBrainz's canonical artist name replaces the right one on many albums) | sure links need ids or full release alignment; the zero-wrong holdout; every link is one event with undo; "this match is wrong" blocks it from returning |
| A source changes its data (a MusicBrainz merge, an edited release) | `mb_redirect` followed; claims superseded, not overwritten; consensus recomputed; the change visible in the sources view |
| Rate limits or a source down | one gate per source; `Retry-After`; sweeps resume; on-demand lookups answer "busy" instead of queueing forever; the health route says so |
| Normaliser drift between Rust and Python | the fixture fails the gate; the catalogue file's fixture hash says when to rebuild it |
| C-day changes a verdict | the identity report and every judge test must be identical before and after |
| Claim table growth | measured at 100k (MD1.4); virtual file claims as the fallback |
| A video-sourced or fan-upload row becomes an own copy by mistake | `PickOwn` requires the explicit confirmation for video-sourced rows; uploads need the strict match |
| Alias poisoning (a channel name, a mis-scrobbled artist) | channel names never enter; listen names enter as `Same` only when the LB mapping or MusicBrainz agrees; aliases keep their sources and can be removed |
| Licence of supplementary data (MusicBrainz tags CC BY-NC-SA, the Spotify dataset) | fetched or prepared by each instance for itself, never bundled, credited (§17 Q8) |
| Two agents edit the same rule file | §12: facade first, move last; no file moves before the merges |

## 16. Prior art
| Project (licence) | What it does | What we take | What we avoid, and why |
|---|---|---|---|
| **beets** (MIT) | autotagger: weighted distance over album and track fields with penalties (missing and unmatched tracks, track length, track index); recommendation levels strong/medium/low/none; sources as plugins (MusicBrainz, Discogs, Spotify, Deezer, Beatport); `mbsync`; `lastgenre` with a canonical genre tree; `chroma` | the distance components for release alignment; recommendation levels as our sure/review/distinct; sources as plugins behind one interface; `lastgenre`'s canonicalisation for MD4 | one winning source per album and no per-field provenance; text-only duplicate keys (research/09 B1) |
| **MusicBrainz Picard** (GPL-2.0-or-later; may be ported, owner session 005) | release matching weighted by track count, lengths, titles, artists, preferred release types, countries and formats; clustering by quorum; AcoustID; scripting | its release-scoring rules (port allowed) for MD1.6; preferred types/countries as settings; quorum for edition facts (G-020) | the desktop and the manual clicking (the owner's four pains); matching as an act of writing files |
| **MusicBrainz server** (GPL-2.0-or-later code; core data CC0, supplementary CC BY-NC-SA) | the data model, relationships, aliases with types, edit history with votes | the entity and relationship model (already followed), redirects, edit history as the idea behind claims with sources | a local mirror for one user (a large PostgreSQL database and its replication), §17 Q10 |
| **Lidarr** (GPL-3.0) | release groups with one monitored release; metadata through its own proxy | the default-edition rule (done); per-album "any release ok" switching as a later idea | depending on a third-party metadata proxy |
| **Navidrome** (GPL-3.0) | tags first; external "agents" in a configurable order for artist images and biographies; configurable identity keys | an ordered, per-source on/off list for info sources (MD2, MD3) | no provenance shown to the user; tags as the only identity |
| **Jellyfin** (GPL-2.0; inspiration only) | per-library metadata providers in priority order; locked fields | the lock idea (we have `user_override`); provider order per field group | writing NFO files silently (we never write before MD8) |
| **Roon, Plex** (proprietary; inspiration only) | merge their own metadata with file tags, with "prefer file / prefer service" choices per category and per album | field-group preferences (§5.4's policies; §17 Q5 lets the owner choose) | closed data |
| **OneTagger** (GPL-3.0) | matchers for Beatport, Discogs, Spotify, Bandcamp, MusicBrainz with fuzzy text and length tolerances | per-platform quirks when MD6 adds those sources | — |
| **spotDL** (MIT), **spotify_to_ytmusic** (MIT) | Spotify → YouTube matching by name and duration | already credited for the stream matcher (CREDITS) | — |
| **ListenBrainz MBID mapper** (GPL-2.0-or-later; rules reimplemented) | listen text → recording with edit-distance classes and detuning | already in `matching` (credited) | its separate detuning list (replaced by the title parser, §3.1) |
| **SongRec** (GPL-3.0-or-later), **Chromaprint/AcoustID** (LGPL-2.1/MIT; service free for non-commercial use), **rusty-chromaprint** (MIT) | audio identification | adapters in MD5 | AcoustID ids as identity |
| **Truth discovery** (TruthFinder, Yin, Han and Yu 2008; Dawid and Skene 1979) | estimate source reliability and true values together from conflicting claims | MD6/MD7: per-source reliability learned from the owner's choices | a full probabilistic model before there is data (constant priors first) |
| **W3C PROV** | provenance as entity, activity, agent | the claim's shape: a value (entity), the lookup or scan that produced it (activity), the source or person (agent) | the RDF machinery |

Credits: added to docs/CREDITS.md (designs learned from; no code copied in MD0).

## 17. Questions for the owner
**Answered (owner, session 016, 2026-12-11):**
| Q | Answer |
|---|---|
| 1 Crate shape | **(b) two crates**: `chorus-metadata` (rules) + `chorus-metadata-sources` (adapters), §4 |
| 2 Catalogue reader | **(a) MD1.7**: "the code and the database are already there" (catalogue branch) |
| 3 C-day | **(a) after both `discovery` and `metadata` merge into main**, one move commit |
| 4 Claim storage | **(a) every source's claims, the file's included**, measured at 100k |
| 5 Disagreements | **(a) badge on the field, review only when identity is affected; per-field policies as proposed in §5.4** |
| 6 Merge length rule | already decided (session 006): **the 2 s rule** with the ISRC refinement (different ISRCs merge on name + length only with a remaster word); max(3 s, 1 %) only for linking to outside sources |
| 7 Offline | **(a) shown values and their source mirrored; claim lists and source records online-only** |
| 8 MB supplementary data | **(a) use it**: fetched by each server, never redistributed, credited (session 005: non-commercial data is fine as an opt-in extra) |
| 9 MB auto-linking | **(a) automatic when sure**, database only, undoable (session 005); tags stay manual (2026-12-11) |
| 10 Reaching MB | the web service at 1 req/s with the record cache; the dump is processed once on the laptop for MD7's training pairs (session 005), not for matching |
| 11 SongRec | optional, opt-in, rate-limited (session 014); on demand per file is the default; a background setting stays off unless the owner enables it |
| 12 listen-merge.py | stays an outside tool (session 014), checked against the name fixture (MD1.3) |
| 13 Band members | **Partly:** "in this Camel case for sure, in general I don't know". So: a library artist set ⊆ the source's, where every extra artist is a **member of the library's band per MusicBrainz membership**, counts as agreement; any other subset goes to **review** (never auto), and its outcomes become `match_label`s; measure on the owner's data before widening the rule |
| 14 Spotify images | **open** (default until answered: none; MusicBrainz/CAA and fanart.tv only) |

The original options follow, kept for the record.

Each with options; the recommended default comes first.

1. **Crate shape.** (a) **One crate `chorus-metadata`, source adapters behind cargo features**
   (honours "in the metadata crate all together"; the store and clients compile only the rules);
   (b) two crates, `chorus-metadata` (rules) and `chorus-metadata-sources` (adapters): simpler
   features, one more crate; (c) rules stay in chorus-domain, adapters in chorus-providers: least
   change, but no single home for the brain.
2. **When the catalogue reader lands.** (a) **In MD1 (MD1.7), right after merging the catalogue
   branch**: discovery's search quality needs the ISRC evidence and `best_match` arrives with the
   merge; (b) in MD6 as the roadmap lists it.
3. **When the rule files physically move (C-day).** (a) **After both `discovery` and `metadata`
   are merged into main, one move commit**, with every caller already on the facade; (b) merge
   `discovery` into `metadata` first and move there; (c) never move, keep the facade forever (two
   homes for the rules).
4. **Claim storage.** (a) **Every source's claims stored, the file's included**, measured at 100k
   (simple to explore and to explain); (b) only non-file claims stored, the file's read from
   `file_tags` when asked (smaller, more code).
5. **Disagreements between sources.** (a) **A badge on the field, and a review item only when it
   affects identity** (a quiet inbox); (b) a review item for every disagreement; (c) nothing
   flagged, the policy decides. And the per-field policies of §5.4: (a) **as proposed** (files
   first for what tags hold, MusicBrainz for the artist's main name and what tags rarely hold);
   (b) MusicBrainz wins wherever a release is surely linked (Picard's behaviour); (c) the file
   always wins.
6. **Automatic merges of two owned recordings.** (a) **Keep the fixed 2 s rule** (session 006)
   for merges, and use the Own profile max(3 s, 1 %) only to link to outside sources; (b) use
   max(3 s, 1 %) for merges too (one owning rule; long tracks merge more easily).
7. **What the clients keep offline.** (a) **Shown values and the source of each are mirrored;
   full claim lists and source records are online-only**; (b) everything mirrored (bigger
   mirror, the phone included).
8. **MusicBrainz supplementary data (tags, genres, ratings: CC BY-NC-SA).** (a) **Use it**, fetched
   by each server for itself, never redistributed, credited (fits "non-commercial is fine as an
   optional extra"); (b) MusicBrainz core data only (genres from files, ListenBrainz, the
   catalogue and Bandcamp).
9. **MusicBrainz matching: automatic when sure?** (a) **Yes: link automatically when ids or full
   track alignment agree with no conflict, review the rest** (database only, undoable; tags stay
   manual); (b) the first full pass goes entirely to review, automatic from then on; (c) always
   review.
10. **How chorus reaches MusicBrainz.** (a) **The web service at 1 request a second with the
    record cache** (under an hour for the library's first pass); (b) the database dump processed
    once on the laptop for bulk matching too (the dump is already planned for MD7's pairs);
    (c) a MusicBrainz mirror on the home server (heavy).
11. **SongRec.** (a) **On demand only, per file, triggered by a person**; (b) a setting that also
    lets the background identification try it on tagless files.
12. **listen-merge.py.** (a) **Stays an outside tool, checked against the name fixture**;
    (b) its dedup rules ported into chorus's importers (one import of several exports inside
    chorus).
13. **Band-member credits** (the catalogue's Camel case). (a) **The library's artists ⊆ the
    source's artists counts as agreement, and a `BandMember` alias (from MusicBrainz
    membership) as a weaker agreement**; (b) the main (first) artist only; (c) strict equality
    (today: the right album copy is skipped).
14. **Spotify image URLs as a cover fallback.** (a) **Yes, last, fetched once into the art
    cache**; (b) no, MusicBrainz/CAA and fanart.tv only.

## 18. Registered work items
New ids G-300–G-308 (a block kept for the metadata track so parallel branches don't collide),
plus the existing ones this plan schedules:
- [G-300] the `chorus-metadata` crate: facades, `Source`, observations, claims, field policies,
  features, purposes, length profiles, the layer rule (MD1.2);
- [G-301] one name fixture for every normal form, the Python ports checked in the gate (MD1.3);
- [G-302] per-field provenance in the store: `source_record`, `claim`, `lookup_cache`,
  `catalogue_link`, consensus materialised, measured at 100k (MD1.4, C-day);
- [G-303] the sources explorer over the API: per-field sources, source records, on-demand lookup,
  link, unlink, use a source's value; wire, OpenAPI, client-core (MD1.8);
- [G-304] the TUI Sources panel and the lookup screen (MD1.8);
- [G-305] the web sources explorer and the side-by-side release comparison (phase D);
- [G-306] C-day: the rule files moved into `chorus-metadata`, one feature extractor under the
  four judges, one length table, `lookup_cache` replacing `mb_lookup` and `lyrics_lookup`, the
  MusicBrainz and LRCLIB clients moved;
- [G-307] the two-way discovery contract: `Wanted`, `AliasBook` without channel names,
  `StreamObservation` intake, expected versions;
- [G-308] `metadata-report.py`: coverage, disagreements, auto/review/none, the wrong-link audit;
- scheduled from the registry: [G-235] (MD1), [G-173] (re-homed here, MD1.7 or MD6), [G-102] (MD2),
  [G-018], [G-019], [G-021], [G-247] (MD3), [G-057], [G-245] (MD4), [G-017], [G-072] (MD5),
  [G-134] (MD6), [G-229] (MD7), [G-190]–[G-199] (MD8), [G-020] (quorum for edition facts, with
  MD1.6).

_Written in session-016 — 2026-12-11 (MD0: the metadata brain, the code inventory on main, catalogue and discovery, the crate, claims and consensus, the rules, the discovery contract, MD1–MD8, questions)._


## Romanised names (session 018, 2026-12-14)

Owner (sessions 005 and 018): show the original with the romanised name as a hint, and find it by the
romanised name too. Until session 018 only an alias from MusicBrainz or the tags could give one, and
nothing showed it.

- **Where a reading comes from:** an artist's own `romanised` alias; else `chorus_search::romanise`.
- **How:** Japanese through [kakasi](https://crates.io/crates/kakasi) (GPL-3.0, a dictionary: 覚醒 is
  *kakusei*; a table-based transliterator reads kanji as Chinese), every other script through
  [any_ascii](https://crates.io/crates/any_ascii) (ISC). Surveyed against the owner's library: about
  100 Japanese names, 15 Cyrillic, 3 Greek, 1 Ethiopic, no Chinese. Han characters alone are therefore
  read as Japanese, unless kakasi finds them impossible in it.
- **Never an identity.** Name keys, matching and merging don't see readings: names that only sound
  alike stay apart. Readings aren't stored, so a better dictionary needs no migration.
- **Search:** the index adds the reading of every name as one more alias (server only).
- **Shown:** `POST /api/romanise` takes a page's texts at once; the web's `Latin.svelte` puts the
  reading beside titles and under lines of lyrics.
- **Not built:** sorting by a generated reading (aliases from sources do sort) [G-368], the TUI's hint [G-367].
