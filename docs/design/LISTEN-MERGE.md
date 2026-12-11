# Merging listening histories into one import (`docs/scripts/listen-merge.py`)

A person moving to chorus usually has the same years of listening in several places: ListenBrainz, Last.fm and
Spotify's own download. Importing each separately duplicates most listens, because the importer's dedup works
within one source. This script merges them **before** import into one ListenBrainz-format zip, the shape
`chorusd import listenbrainz` (and the web import) already reads. So no new importer is needed, and every
source fact survives in each listen's `original`.

## Formats met in real exports (2026-12)
| Format | Recognise by | Fields | chorus reads it directly? |
|---|---|---|---|
| ListenBrainz export zip | `user.json`, `listens/<y>/<m>.jsonl`, `feedback.jsonl` | `listened_at` (start, float), `recording_msid` (top level), `track_metadata{artist_name, track_name, release_name, additional_info, mbid_mapping}` | yes |
| ListenBrainz old export | one JSON array | same objects; `recording_msid` **inside `additional_info`** | yes |
| Last.fm CSV (lastfm.ghan.nl, benjaminbenben exporters) | header `uts,utc_time,artist,artist_mbid,album,album_mbid,track,track_mbid` | `uts` = start; blank MBIDs are `""` | **no** (the Rust importer reads the API's JSON pages); the merge script reads it |
| Spotify Extended Streaming History | `Streaming_History_Audio_*.json` | `ts` = **end**, `ms_played`, `master_metadata_*` (album artist, not track artist), `spotify_track_uri`, `reason_*`, `skipped`, `shuffle`, `offline` | yes |
| Spotify Account Data | `StreamingHistory_music_*.json` | `endTime` (minute, local), `artistName`, `trackName`, `msPlayed`; only the last year | no (superseded by the extended history) |
| Spotify Account Data library | `YourLibrary.json`, `Playlist1.json` | liked tracks; playlists with track names + URIs | through `docs/scripts/spotify-playlists-to-jspf.py`, which writes JSPF that chorus imports |
| Exportify CSV | header `Spotify ID,Artist IDs,Track Name,Album Name,Artist Name(s),Release Date,Duration (ms),Popularity,Added By,Added At,Genres,…` (newer versions add ISRC) | one file per playlist (+ `liked_songs.csv`) | yes, as playlists (A5) |
| SpotMyBackup JSON | `{"playlists": {name: {name, id, tracks: [{id, uri}]}}, "saved": [{id, uri}]}` | Spotify ids only | no: needs a catalogue lookup for names |

## Merge rules and why (measured on a real seven-year history)
1. **Normalise** each source to: start, artist, title, release, MBIDs, track length, played time. Spotify's
   start is `ts − ms_played`.
2. **Same listen:** same normalised title (NFKD, case-folded, alphanumerics only, non-Latin scripts kept), a
   compatible artist (equal, one containing the other, or the two times within 120 s, because Spotify gives the
   *album* artist), and starts within **300 s for LB↔Last.fm** (one scrobble seen by both: 93 % at 0 s, the rest
   are client clock or queue delays up to ~5 min) and **600 s for Spotify↔scrobble** (offline plays are
   stamped late). Matching is **one-to-one, nearest first**, so a song on repeat stays several listens.
3. **The merged listen takes each field from the best source:** LB first (msid, MBID mapping), then Last.fm,
   then Spotify (track URI as `spotify_id`, `duration_played_ms`, and `reason_end`/`skipped`/`shuffle`/
   `offline` under `chorus_spotify`). `chorus_sources` lists every source that saw it.
4. **Spotify-only rows** need the listen rule (≥ 4 min, or ≥ 50 % of a track over 30 s). Spotify doesn't export
   track lengths, so the length comes from any other listen of the same song. If no length is known, the row is
   kept when played ≥ 30 s and tagged `chorus_listen_rule: "unknown_length"`, and the server judges it again
   once linked. Most Spotify-only rows are skips.
5. **Older exports of the same service** are deduplicated by time + title. Old Last.fm CSVs add no listens (every
   timestamp survives in a newer export), but where the **names changed** under the same timestamp and title,
   that is Last.fm's own correction. It goes to `<out>.aliases.json` as artist-alias evidence (`Allman Brothers
   Band → The Allman Brothers Band`, romanised → native-script Japanese names) for identity work.

6. **Spotify's export repeats rows** (same end time + track, sometimes another `ms_played`): one play written twice.
   The first is kept (`spotify_duplicate_row` in the report).
7. **Second chance, inside the merged list** (only listens with *disjoint* source sets, since one service never
   reports one play twice; one-to-one, nearest first):
   - **End-stamped scrobbles:** some scrobblers stamp a listen when it ends, so the same play sits one
     track length apart. Same title, window = track length + 120 s.
   - **Version suffixes:** Spotify writes `Title - Remastered 2011` where a scrobbler rewrote it as
     `Title - 2011 Mix`. Same *base title* (cut at ` - `, `(`, `[`, ` feat.`, `: `), window 60 s.
   Every second-chance merge is written to `<out>.merges.txt` for review. A sample of 28 was all correct.

8. **The same play reported twice, whatever the sources** (added after the quality pass, owner's request):
   - **Same play:** same title, compatible artist, starts closer than half the track (at least 30 s). One
     person cannot hear one song twice at once. Catches a scrobbler double-submitting (both copies reach LB
     through its Last.fm importer, so LB and Last.fm are *not* independent there), LB holding a direct
     submission *and* its importer copy, and Spotify rows written twice with another `ts`. 1,732 merges.
   - **Same second:** different sources within 2 s with similar titles (one contains the other, same base
     title, or ≥ 0.8 similar): names one service corrected later; the artist may differ entirely (native
     script vs romanised). 293 merges. Offline batches put several songs on one second but they are different
     titles, so they stay apart.
   - **Double scrobble:** two Last.fm scrobbles of one song exactly one track length apart (±20 s), only one
     backed by a Spotify play, inside the Spotify history's span: one scrobbler stamps the start, another the
     end; a real replay on Spotify would leave a second Spotify row. Most gaps are the length ±2 s, and in 514
     cases LB's own direct submission also saw one play. 1,315 merges; the kept listen takes the Spotify start.
   - The duplicate with the best source keeps its record (LB first: msid + mapping); a Spotify skip next to
     the real play keeps the longer `ms_played`. In rules 2–3 a Spotify skip (< 30 s) loses the scrobble to
     a real play nearby.
   All are listed in `merges.txt` under `collapse:same_play`, `collapse:same_second`, `collapse:double_scrobble`.

## Quality checks run on the real merge (session 014)
- **Exact duplicates left after rules 1–7** (first pass of checks): 15 listens with the same song in the same
  second (a Spotify row written twice with another `ts`), ~430 of the same song again within 60 s, ~300 pairs
  stamped within 2 s whose names one service corrected later, and ~1,300 pairs of two Last.fm scrobbles one
  track length apart against a single Spotify play. The owner: *"if the entries have the same song at exactly
  the same time you should dedup them, check more other things like that"*: rule 8.
- After rule 8: no song twice in the same second, none within 5 s, 1 within 30 s (a short track replayed).
  `chorusd import listenbrainz` of the result stored every row but one (1 judged a duplicate by chorus's
  own rule, down from 333), 0 refused.
- **Checked, left alone:** ~2,600 different songs starting < 30 s apart (skips and start-estimate jitter, not
  duplicates); 29 listens whose played time exceeds 1.5 × the mapped track length (a wrong MBID mapping on the
  LB side, for the server's matcher to judge); 2 seconds holding ≥ 3 listens (offline batches: different songs
  of one album, real).
- Spotify Account Data `StreamingHistory_music_0.json` adds nothing: all but 4 of its rows are in the extended
  history.

## Playlists: `docs/scripts/spotify-playlists-to-jspf.py`
The owner's choice: convert to JSPF now (no native importer yet), write **every dated version**, and mark the
newest of each for import, which the owner does by hand. Inputs: Exportify zips/CSVs (both header generations:
`Spotify ID,Artist IDs,…` and the newer `Track ID,…,Record Label`), Account Data `Playlist1.json` +
`YourLibrary.json`, SpotMyBackup JSON (ids only; names resolved from every other source, the streaming history
included). Output: `latest/` (newest version; playlists gone from the newest export under
`latest/Spotify (deleted)/`), `history/<date>/`, `likes/spotify-liked-<date>.jspf` (the newest likes only),
`index.json`.
- Exportify's file name is the playlist name with everything but `[a-z0-9 -]` dropped (underscores too), then
  spaces → `_`. A name with no ASCII letters becomes `.csv`.
- chorus keeps **one playlist per name, case-insensitively**, so a colliding name gets ` (2)`.
- Checked: `chorusd scan` of a scratch library holding `latest/` + `likes/` created all 104 playlists, 0 unreadable.

## Where the data lives
The owner's raw exports and the built files: `~/Projects/data/music-history/` (private, outside every repo),
with `build.sh` (rebuilds `built/` from `raw/`, deterministic) and a `MANIFEST.sha256`.

## Outputs
- `<out>.zip`: the LB-format master (`listens/…`, the newest LB `feedback.jsonl` for loves/hates, `user.json`).
- `<out>.report.json`: rows per source, matches per source pair and minute, Spotify drops by reason, totals by
  source set.
- `<out>.aliases.json`: old name → current name.

## Watch out
- The merged file is the input for a **fresh** import. Importing it on top of separately imported sources
  still relies on the importer's own dedup.
- Privacy: Spotify's `ip_addr`, user agent and username are never copied.

_Updated in session-014 — 2026-12-11._
