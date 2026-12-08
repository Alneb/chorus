# Research 04: the scrobble projects the owner pointed at (2026-12-08)

_Read from their GitHub pages and docs in session 001. These are HTML reads, not checked-out source.
Licences come from GitHub's sidebar._

## Alistral: Rust "power tools for ListenBrainz"
- **Links and status:** [docs](https://rustynova016.github.io/Alistral/), [repo](https://github.com/RustyNova016/Alistral). **MIT.** Beta, ~85★.
- **Workspace:** `alistral_cli`, `alistral_core`, `interzic` (maps recordings to Subsonic IDs), `musicbrainz_db_lite` (a local MusicBrainz cache), `symphonize`, `yumako_jams` (radio pipelines).
- **Data model:** listens keyed by **MessyBrainz ID (MSID)**, which groups identical unlinked submissions. Linking one listen links all with the same MSID.
- **Tools:**
  - `report` (Wrapped-style, any interval), `daily`;
  - `stats top` (count or duration);
  - `lookup` (last30/90/365 or from/until);
  - `compatibility A B`;
  - `unlinked`, `wrong-mapping`, `unstable duplicates`;
  - `musicbrainz clippy`;
  - `radio circles|underrated|rate|overdue|shared`, `bump`/`timeout`;
  - `yumako-jams` user-defined radio pipelines (seeders, filters, joins, mappers, scorers, limiters).
- **Related crates:** `musicbrainz_rs` (Alistral's fork) and `listenbrainz-rs` ([InputUsername](https://github.com/InputUsername/listenbrainz-rs)). Check their licences before depending on them.
- **chorus takes:**
  - `MessyKey` (the MSID idea);
  - the unlinked and wrong-mapping tools as a UI page;
  - the report and timeframe definitions;
  - radio as a pipeline (PLAN §5).

## Maloja: self-hosted scrobble database
- **Links and status:** [repo](https://github.com/krateng/maloja). **GPL-3.0.** Python, ~1.9k★. Security-fix-only maintenance; its successor is [maloja-rs](https://github.com/krateng/maloja-rs) (worth watching).
- **Model:**
  - artists stored as strings, with no MBIDs in its scrobble format;
  - artist "associations" (subunits and solo projects);
  - **multi-artist tracks credit every artist in the charts**;
  - custom images;
  - server-side `rules.info` normalisation.
- **APIs:**
  - `/apis/mlj_1/newscrobble` (`artists`, `title`, `album`, `albumartists`, `duration`, `length`, `time`);
  - `/apis/listenbrainz`, `/apis/audioscrobbler`, `/apis/audioscrobbler_legacy`;
  - proxy scrobbling (forwards to other services);
  - [API.md](https://github.com/krateng/maloja/blob/master/API.md) has scrobble timing guidance: 50 % or 4 min, with split scrobbles for long plays.
- **Imports:** Last.fm, Spotify export, ListenBrainz export, other Maloja instances.
- **chorus takes:** the credit-every-artist rule, the timing and split rules, the API-key-per-client pattern, and Maloja-export import.

## listendeck: static web utilities
- **Links and status:** [repo](https://github.com/snw-mint/listendeck). **GPL-3.0.** HTML/CSS/ES modules with Vite; no backend.
- **Tools:**
  - Wrapped ("listening club", "obsession streak", story card);
  - Charts (weekly/monthly with real minutes, "obsession peak");
  - Match (taste compatibility);
  - Lyrics (lrclib);
  - Cards (9:16 / 1080×1920 stories, 1:1 lyric cards);
  - colours extracted from cover art.
- **chorus takes:** product ideas for Wrapped and stats (PLAN E7), and the card formats.

## Koito: ListenBrainz-compatible scrobbler
- **Links and status:** [repo](https://github.com/gabehf/Koito), [docs](https://koito.io). **MIT.** Go; SQLite migrations in `db/migrations_sqlite`; ~1.4k★; marked unstable.
- **Schema (from `001_initial_schema.sql`):**
  - `artists(id, musicbrainz_id UNIQUE, image, image_source)` + `artist_aliases(artist_id, alias, source, is_primary)`;
  - `releases(..., various_artists)` + `artist_releases` + `release_aliases`;
  - `tracks(id, musicbrainz_id UNIQUE, release_id, duration)` + `artist_tracks(artist_id, track_id, is_primary)` + `track_aliases`;
  - `listens(track_id, listened_at, user_id, client)` with **PK (track_id, listened_at)**;
  - views `*_with_name` pick the primary alias; a trigger deletes orphan releases;
  - users, api_keys (labelled) and sessions.
- **Lessons:**
  - names are aliases with a source and a primary flag (good for messy imports);
  - nullable unique MBIDs;
  - credits as a join table;
  - **weakness:** the listen PK collapses same-second duplicates, so chorus uses a surrogate id.
- **Other features:** imports (Maloja, LB, Last.fm, Spotify) and relaying to another LB server.
- **chorus takes:** the alias schema pattern, the importers (MIT, ported), and relaying (our outbox).

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
