# Identity: one song, one album, one artist, however many copies and names

**Status:** proposal (session 005, 2026-12-09), from the owner's request below. Nothing here is built yet beyond what §1 lists. Prior-art survey still to do (§6).

## The owner's request
> "same songs, same albums, but different formats should be the same song, with a format selector on the UI, or automatic: the original ripped FLAC, a transcoded Opus, and a downloaded Opus from Spotify or YouTube. Detect different releases of the same album and group them together. Be smart about artists: group them, no duplicates. Relations between artists: A Silver Mt. Zion has a zillion slightly different names, and they are related to GY!BE and other spinoffs; Extremoduro, Robe, Extrechinato…"

## 1. What the schema already has (0001_schema.sql)
The MusicBrainz-shaped layers exist:
- **artist**;
- **release_group** (the "album" as an idea);
- **release** (one edition);
- **recording** (the song as performed);
- **track** (a recording on a release);
- **local_file** (a copy on disk, with codec, bitrate and tree: `ORIGINALS`, `Sync`, `SORT`, `Discover`).

Several `local_file`s can already point at one track, and names are **aliases** with a source, never a single column. In PLAN §3.2, `Asset` already foresees `Remote{ProviderRef}` and `CdTrack`. What's **missing**:
- deciding that two copies *are* the same thing when their tags differ (today identity = MBID, or else a `tag_key` from the tag text);
- merge/split with history;
- artist relations;
- a per-play format choice.

## 2. Copies of one song (assets)
- One **recording** gets every copy of it as an **asset**:
  - the ripped FLAC in `ORIGINALS`;
  - its Opus transcode in `Sync`;
  - a YouTube/Spotify-sourced Opus;
  - a CD track;
  - a stream-only remote.
- Each asset records its **provenance**:
  - `Rip{verified}`;
  - `TranscodeOf{asset}` (a generation: a transcode of a lossy file is flagged);
  - `Download{provider}`;
  - `Purchase{store}`;
  - `Capture` (M7).
- It also records its **quality**: lossless or lossy, codec, bitrate, sample rate, bit depth. Later perhaps a measured "true quality" (spectral cutoff detection catches a "FLAC" that is really an upsampled MP3).
- **Same-song evidence**, strongest first:
  1. same MBID or ISRC;
  2. **same audio fingerprint** (AcoustID/Chromaprint; also proves a transcode is of *this* master);
  3. same release + disc/number + duration within 2 s;
  4. normalised artist + title + duration.

  Each merge stores its evidence and confidence; low confidence goes to review.
- **Different versions stay different:** a live take, a remaster, a radio edit and a re-recording are different *recordings*, linked by a `VersionOf` relation (MusicBrainz models this as works and recordings). The "same song" view groups them under one **work**, collapsed by default.

## 3. Choosing which copy plays (the format selector)
- **Automatic per device and network** (the default), e.g.:
  - desk TUI on the home network → the best lossless;
  - phone on mobile data → an existing Opus asset, else transcode;
  - phone offline → whatever is pinned.

  Rules live in a profile per device, editable in the UI.
- **Manual:** a selector in the UI lists every asset with its badge (FLAC 24/96 rip, Opus 160 transcode, YouTube Opus 128), and the choice can be remembered per song or album.
- **Never transcode from a lossy copy when a lossless one exists.** Prefer an existing Opus over a fresh transcode (saves the server's CPU).
- **Scrobbles, likes, stats and playlists attach to the recording, never the file,** so they survive replacing a copy.
- **Upgrades:** when a better copy arrives (a YouTube download replaced by a FLAC rip), the history stays; the old asset can be retired automatically (policy).

## 4. Albums and their editions
- **release_group** = the album; **release** = an edition (the original, a remaster, a deluxe edition, a vinyl, a Japanese edition with a bonus track).
- The library shows **one album** with an edition picker; a default edition is chosen per album (owned lossless, then the original, else the most complete).
- Without MBIDs, editions are grouped by normalised title (stripping "(Deluxe Edition)", "[Remastered 2011]", etc. by shape, not a fixed list), the album artist, and the overlap of their recordings (fingerprints).
- "This deluxe has 4 tracks you don't have" becomes a want-list item (M5/M8).

## 5. Artists: one entity, many names, and a graph
- **One artist, many aliases:** "A Silver Mt. Zion", "The Silver Mt. Zion Memorial Orchestra & Tra-La-La Band", "Thee Silver Mt. Zion Memorial Orchestra"… all aliases of one artist (MusicBrainz has them, with periods: "credited as … from 2005 to 2007"). The release keeps its *credited-as* text, so albums show the name printed on them.
- **Dedup evidence:**
  1. MBID;
  2. shared releases or recordings;
  3. normalised name (case, accents, "The", "&"/"and", punctuation, "Thee") plus overlapping members or labels.

  A same-name collision (two bands called "Nirvana") is kept apart by disambiguation, never merged on the name alone.
- **Relations, as a typed graph:**

  | Relation | Example |
  |---|---|
  | `MemberOf{from, to, instruments}` | Efrim Menuck in GY!BE and Silver Mt. Zion; Roberto Iniesta (Robe) in Extremoduro |
  | `SoloProjectOf` | Robe ← Roberto Iniesta |
  | `SideProject` / `SpinOff` | Silver Mt. Zion ↔ GY!BE; Extrechinato y Tú ↔ Extremoduro / Robe |
  | `RenamedTo` | Name eras of one entity |
  | `CollaboratesWith`, `TributeTo`, `SupportingMusicianOf` | |

  The source is MusicBrainz artist-artist relations first (it has these), plus Wikidata; the owner can add or correct relations.
- **The UI:**
  - an artist page shows "Related: members, other projects, spin-offs";
  - an optional **family view** (GY!BE + Silver Mt. Zion + Thee More Shallows + Set Fire to Flames…; Extremoduro + Robe + Extrechinato y Tú…);
  - a "play the family" radio (M9);
  - stats can roll up by family.

## 6. Merging safely
- **Every merge and split is an event with evidence, confidence and an undo** (the same journal as the tagger's write history, decisions_owner §M5). Automatic above a threshold, the review queue below it. The owner corrects once; the correction is a `user`-sourced fact that later scans and providers never override.
- Scans must keep merged identities stable (a merge survives a rescan, a re-tag, a file move).
- **Prior art to survey before building:**
  - MusicBrainz's own model (works, recordings, release groups, artist credits, relationships);
  - beets (duplicates plugin, `albumtypes`);
  - Picard's clustering;
  - Lidarr's release-group/edition handling;
  - Navidrome's and Jellyfin's album grouping (and their bugs);
  - Roon (the best-known "same album, many versions" UI, inspiration only: proprietary);
  - AcoustID;
  - Discogs master/release;
  - the owner's coldstore `identify.rs`.

## Owner's answers (2026-12-09)
- **Versions:** a remaster is the **same song** as the original (merged). Live takes, radio edits and re-recordings **are still shown grouped** under the song (one entry with a versions expander, as in §2); they are only *counted* separately: each has its own scrobbles and stats, marked with its version (live, edit, re-recording). Confirmed by the owner: "they still show up grouped, just the scrobbles are marked different".
- **Family stats:** each artist counts on its own; a family toggle in stats/Wrapped.
- **Merges:** automatic when sure (fingerprint, MBID), with undo and a "recent merges" list; doubtful ones go to review.
- **Old copies:** a cleanup *suggestion* you confirm, tucked away in settings (not pushed at you); nothing is deleted automatically.
- The owner links this to **today's chaotic music folders on files.homeserver.ovh** (the `ORIGINALS`/`Sync`/`SORT`/`Discover` trees): identity and M5's organiser must untangle them together.

## Where it goes in the plan
- §2–§4 (assets, editions, selection) belong to **M4/M5**, the format profile per device to **M3/M6** clients, artist relations to **M4** (providers), and the family radio to **M9**.
- A schema migration adds: asset provenance, `recording_relation`/work, `artist_relation`, and a `merge_event` journal.

_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (proposal, from the owner's request)._
