# Research 00: what exists today (coldstore, tuna, Jellyfin, Atlas)

_Surveyed in session c25864f3 (an exploration agent over coldstore) and in session 001. This is the starting point chorus replaces or absorbs._

## coldstore's music subsystem (inspiration for chorus's M5, which is designed from scratch)
- **Design:** `coldstore/docs/design/MUSIC-SUBSYSTEM.md` (approved 2026-08-23) and `MUSIC-UI-REDESIGN.md` (triage one album at a time; browse by search).
- **Library layout** on the SSD at `/ssd/media/<owner>/Music/`:
  - `ORIGINALS/` (lossless: `RIPS/`, `DOWNLOADS/`, `OSTs/`);
  - `Sync/` (lossy: `Spotify/`, `YT/`, `OSTs/`, `RIPs/`, `Other/`, `Playlists/`, `ListenBrainz_recommendations/`), mirrored to the laptop and phone;
  - `SORT/` (the inbox).
- **Pipeline:** get → inbox → scan → identify (MusicBrainz, Discogs translated into MusicBrainz's JSON shape) → review in the web UI → write tags in place (lofty, `tags::write_once`) → place into `ORIGINALS/` + `Sync/` (copy, or Opus encode for lossless).
- **Rules:**
  - never re-encode lossy;
  - never move existing files (the 326 messy tracks are fixed in place);
  - FAT-safe names within 255 UTF-16 units;
  - fingerprinting only as a fallback;
  - the UI as capable as the video organiser's.
- **Modules** (`coldstore/backend/src/music/`):
  - `scan`, `tags`, `identify`, `discogs`, `naming` (`SafeName`, ported to chorus-domain), `placement` (`SyncSource::{CopyVerbatim, EncodeOpus}`), `dedup`, `library`, `art`, `preview`, `lyrics`, `wire`;
  - acquire: `ytdlp.rs` (the only yt-dlp command builder, guarded by a test), `ytm.rs`, `bandcamp.rs`, `purchases.rs`, `soundcloud.rs`, `slskd.rs`, `fetch.rs` (pool: default 3, max 8 — tuna once spawned 200 yt-dlp processes), `cover.rs`.
- **HTTP:** everything goes through `util/http.rs`, which passes keys to curl on stdin.
- **Tables:** `music_track`, `music_dup`, `music_bandcamp_fetched`, `music_job`. Settings: `music_*` in `settings.rs:266-303`.
- **Endpoints:** `/api/music/*` (`music.rs:377-429`).
- **Search quality:** `coldstore/tools/music-ytm-corpus.py`: 75 % of tracks found, 80 % of releases, artist pages carry 91 % of albums.
- **Open items there:**
  - the derive job (Opus for all of `ORIGINALS/`);
  - `music_sync_mirror` is unused;
  - slskd enqueue untested; the logged-in Bandcamp flow untested;
  - the old Svelte UI still deployed;
  - no claims on files.
- **Not built:** the ListenBrainz playlist feature (spec `coldstore/docs/TASKS.md:1900-1952`, §157g). [G-069]

## tuna (retired by chorus's TUI, M3)
- **Code:** `~/Projects/apps/tuna`, about 9k lines of Rust: ratatui, ratatui-image, mpv over IPC, souvlaki, rustfft visualiser, lofty, ureq, tiny_http (a web UI), ytm_helper.py.
- **Problems:**
  - it duplicates coldstore (YT Music explorer, downloads, web UI);
  - its playback state lives in two places (tuna's queue and mpv's playlist), and its notes record the drift and the workarounds (`docs/memory/tuna-ytmusic-explorer.md`: mpv touched only on the UI thread, a barriered `mpv::batch()`, `load_via_file()` because writing thousands of `loadfile` commands blocked the socket).
  - Its scrobbling works.
- **To port:** `lyrics.rs`, `metadata.rs` scoring, `media.rs`, the visualiser, `sync.rs` (the LB playlists, with its bugs fixed).
- **Never print** `~/.config/tuna/config.json` (live LB/Last.fm credentials).

## Jellyfin + Finamp
Jellyfin serves `Music/Sync` to Finamp. The owner finds it slower every week and its scrobbling broken.
chorus replaces it for music; Jellyfin keeps video. A Finamp-compatible API subset is optional (M14).

## Atlas (for the capture plugin and the UI style)
- **UI:** Svelte 5 + Tauri; `docs/guides/UI-STYLE.md` (rules distilled from a design skill, Vercel's guidelines and Practical Typography).
- **Quick capture:**
  - a native egui box on desktop (`docs/guides/CAPTURE.md`) and an Android capture app (Java widgets + Rust over JNI, no Gradle: `docs/guides/ANDROID.md`);
  - plugin hooks `on = "capture" | "start" | "fs" | "log"` (`docs/guides/PLUGIN-API.md`).
  - BACKLOG: "Phone capture: what is on screen in each app (YouTube, YT Music, Spotify…)".
- **TypeScript:** only `strict`, no eslint. chorus goes stricter.

_Updated in session-001 — 2026-12-08._
_Updated in session-004 — 2026-12-08 (M5 from scratch)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
