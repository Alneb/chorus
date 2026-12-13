# Research 15: writing tags, renaming and reorganising files

**Question (owner, 2026-12-11):** chorus may now write to the library ("the read-only was for the
tests"). How do existing tools write tags into audio files, rename and move them by a template,
show what they would do first, and take it back? What do we reuse, what do we avoid, and why?
This survey feeds [design/TAGS-AND-RENAMER.md](../design/TAGS-AND-RENAMER.md) (gaps G-190–G-199,
under the umbrella gaps G-134 and G-135).

**Method:** documentation and behaviour of each tool as known on 2026-12-11; the `lofty` 0.26.0
source in the local cargo registry (read, not modified) for its write path; the owner's library
measured read-only (paths listed, tags taken from a copy of an earlier scan database, nothing in
the library opened for writing). Facts marked *(check at build)* are from memory of the tool's
docs and must be re-read when the code is written.

## 1. The owner's decisions this answers
- **The library is writable; read-only stays an option** for tests and demos, and
  `--read-only-library` locks it (SETTINGS.md §Slice 5).
- **The tag writer is never automatic: manual only, through the API and the UI.** This replaces
  the session-005 "automatic when sure" rule for file writes. The learned scorer (M5) may still
  *propose* tag changes, but a person applies them.
- **Tags follow Picard's mapping** (ID3v2.4, Vorbis comments, MP4 atoms; MusicBrainz ids;
  multi-value artists; ISRC; release type…), with Picard's documented table as the reference.
- **Renamer and folder reorganiser: manual, with a dry-run preview, journaled and undoable,** by a
  configurable Picard/beets-style template whose default reproduces the owner's current layout
  (soundtracks under their composer).
- **Playlist files are written automatically, behind a settings toggle.**

## 2. MusicBrainz Picard (GPL-2.0-or-later; the owner allows porting it)
**Tag mapping.** Picard's documentation has an appendix, "Picard Tag Mapping", a table from
Picard's internal variable names (`album`, `albumartist`, `artists`, `musicbrainz_trackid`…) to
each format's native key: ID3v2.3/2.4 frames, Vorbis comment fields (FLAC, Ogg Vorbis, Opus,
Speex), APEv2 keys (Monkey's Audio, WavPack, Musepack), MP4 atoms (`©nam`, `aART`, freeform
`----:com.apple.iTunes:<NAME>`), ASF/WMA attributes and RIFF INFO. It is the de facto standard
that other tools read (beets, Navidrome, Jellyfin, foobar2000's MusicBrainz conventions, Mp3tag's
MusicBrainz mapping). **We take the table as the reference for chorus' mapping**, restated in the
design doc as a typed table; the mapping is an interoperability fact (which frame holds which
field), so restating it copies no code. Points worth keeping from it:
- **Multi-value fields.** ID3v2.4 stores several values in one text frame, NUL-separated; ID3v2.3
  has no multi-value text frames, so Picard joins with a configurable separator (default `/`).
  Vorbis comments repeat the field (`ARTISTS=A`, `ARTISTS=B`). MP4 freeform atoms hold several
  `data` atoms. Picard writes **`ARTIST` as the printed credit** ("Daft Punk feat. Pharrell
  Williams") and **`ARTISTS` as the separate names**, the convention chorus' scanner already reads.
- **MusicBrainz ids** go to `TXXX:MusicBrainz …` frames in ID3 (except the recording id, which is
  `UFID:http://musicbrainz.org`), to `MUSICBRAINZ_*` fields in Vorbis/APE and to
  `----:com.apple.iTunes:MusicBrainz …` atoms in MP4.
- **Release type/status/country** go to `TXXX:MusicBrainz Album Type` / `RELEASETYPE` etc.;
  ISRC to `TSRC` / `ISRC` / `----:ISRC`.
- **Dates:** ID3v2.4 `TDRC` (recording time, used as "date") and `TDOR` (original release); in
  v2.3 `TYER`+`TDAT` and `TORY`. Vorbis `DATE`, `ORIGINALDATE`, `ORIGINALYEAR`.
- **Credits** in ID3v2.4: `TMCL` (musician credits, `instrument → name` pairs) and `TIPL`
  (involved people: producer, engineer, mix, arranger…); v2.3 has only `IPLS`. Vorbis uses
  `PERFORMER=Name (instrument)` and one field per role.

**Saving options** *(check at build)*: "write ID3v2 version 2.4 / 2.3" (2.4 default), the v2.3
join string, "clear existing tags" (off by default), "preserve these tags from being cleared",
"remove ID3/APE tags" for some formats, "preserve timestamps of tagged files" (off by default),
"save images to tags" / "save images as separate files" (a cover file name pattern, `cover`),
"embed only one front image".

**File naming.** A "file naming script" in Picard's tagger script language: `%variable%`
substitution and `$function(...)` calls (`$if`, `$if2`, `$num`, `$left`, `$lower`, `$gt`,
`$getmulti`, `$firstalphachar`…), with `/` making folders. Options: "rename files when saving",
"move files to this directory when saving", "move additional files" (glob patterns such as
`*.jpg *.png *.lrc`), "delete empty directories", "replace non-ASCII characters", "Windows
compatibility" (replaces `<>:"|?*\`, trims trailing dots/spaces) and "Windows long paths".
Several named naming scripts can be kept and one picked.

**Undo and history:** none once a file is saved. Unsaved changes can be reverted per file; a
saved file's old tags are gone unless the user kept a backup. This is pain point #3 of the four
the owner listed (session 005), and the main thing we do better.

**What we take:** the mapping table; `ARTIST` (printed) + `ARTISTS` (names); MBIDs in their
standard places; the "move additional files" idea (our sidecars); Windows compatibility as an
option; several named templates. **What we avoid:** a Turing-complete script language for paths
(Picard's scripts are hard to read, untyped, and fail at run time; ours is a small typed grammar,
§7); saving without a preview; no undo; "preserve timestamps" (it hides a changed file from tools
that compare size and mtime, Syncthing among them, and the owner syncs the library).

## 3. beets (MIT)
**Path formats.** `paths:` in the config maps a query to a template: `default:
$albumartist/$album%aunique{}/$track $title`, `singleton:`, `comp:`, and any query, e.g.
`albumtype:soundtrack: Soundtracks/$album/$track $title`. The first matching query wins.
`$field` substitution plus functions: `%if{c,t,f}`, `%ifdef{field}`, `%upper{}`, `%lower{}`,
`%left{s,n}`, `%asciify{}`, `%first{}`, `%aunique{}` (adds a disambiguator only when two albums
would share a folder), `%time{}`. `replace:` is a regex → replacement map applied to every path
component (defaults strip `/`, leading `.`, control characters, trailing spaces, Windows-illegal
characters); `asciify_paths`, `max_filename_length`, `path_sep_replace`.

**Moving.** `beet move` moves files that don't match the current path formats; `-p/--pretend`
prints what would move without moving; `-c` copies; `-e` exports a copy elsewhere; a query limits
it. Album art (`art_filename`) moves with its album. beets updates its database path in the same
step, so its identity (the item id) survives the move. `import` can copy, move, hard-link or
leave files in place. **There is no undo**, and `beet move` reports collisions by adding `.1`
suffixes rather than stopping.

**Writing tags.** `beet write` / `import.write`: beets writes through mediafile (its own layer on
mutagen), mapping fields close to Picard's. `beet modify` changes the DB and (by default) the
files. Hand edits are overwritten by `mbsync` (MANUAL-EDITS.md already lists this as avoided).

**What we take:** first-matching rule per kind of release (our typed conditions); `%aunique`
(our `edition` disambiguation, only when needed); the default sanitiser shape (strip `/`,
leading dots, control characters, trailing spaces); `--pretend` as the default, not a flag;
moving folder art with its album; updating the DB path in the same step as the move.
**What we avoid:** `.1` suffixes on collisions (a collision is a refusal in the preview); no undo;
regexes for the replace map in a config the owner edits (a typed sanitiser profile instead).

## 4. Mp3tag (proprietary freeware: inspiration only)
A spreadsheet of files, edit any field of many files at once; "Tag → Filename" and "Filename →
Tag" converters with format strings (`%artist% - %title%`), each with a **preview list showing
old and new names before anything happens**; "actions" (macros: replace, case conversion, split
fields), web sources (MusicBrainz, Discogs) and an **undo of the last operations** in the
session. Its format strings use `$if()`, `$num()` and similar functions. **Taken (design only):**
the preview list of old → new for every file, editing many files at once with "keep" for fields
that differ, undo as a first-class button. **Avoided:** undo that lives only in the session
(ours is in the journal and survives a restart).

## 5. puddletag (GPL-3.0) and Kid3 (GPL-2.0-or-later, *check at build*)
puddletag is an Mp3tag-like editor for Linux on mutagen: a spreadsheet view, tag sources, actions,
**undo** in the session, rename by pattern with a preview dialog. Kid3 edits tag 1 / tag 2 side
by side, converts ID3v2.3 ↔ 2.4, has "apply filename format" with previews and handles every
format through TagLib. Both confirm the shape: preview first, edit many files, keep fields that
differ ("<keep>"). Nothing to copy: they are Python and C++ GUIs.

## 6. Bulk renamers with dry runs and undo: f2 (MIT), brename (MIT), nomino (MIT/Apache, *check at build*)
- **f2** (Go) is a dry run by default (`-x` executes); it detects **conflicts** before renaming
  and names them: an empty file name, the target already exists, two sources to one target,
  trailing periods or spaces, invalid characters, a path too long; renames in an order that
  avoids temporary clashes (A→B, B→C done as B→C first); and keeps **a backup file of every
  operation, so `f2 -u` undoes the last run**.
- **brename** keeps the last run's renames in a file and undoes them with `-u`; it checks for
  overwrites first.
- **nomino** (Rust) writes a map file of the renames, which a later run reverses.

**What we take:** dry run as the default (the apply call needs the preview's id); f2's conflict
categories as the preview's typed statuses; ordering moves so chains and swaps go through a
temporary name; an undo log written **before** the first move. Ours lives in the journal, not a
loose file.

## 7. Template languages compared
| Tool | Syntax | Typed? | Conditionals | Failure mode |
|---|---|---|---|---|
| Picard | `%var%`, `$func(...)` | no (strings) | `$if`, `$if2`, `$gt`… | an unknown variable is empty at run time |
| beets | `$field`, `%func{}` | no | `%if`, `%ifdef`, path query per rule | unknown field renders as `$field` literally |
| Mp3tag | `%field%`, `$func()` | no | `$if` | empty |
| foobar2000 title formatting (proprietary; inspiration) | `%field%`, `[ ... ]` | no | `[ ]` drops the block when a field inside is missing; `$if` | empty |
| Lidarr (GPL-3.0) | `{Artist Name}`, `{track:00}` tokens | tokens are a fixed list | none | an unknown token is refused in the settings form |

**What we take:** fixed, known fields like Lidarr (an unknown field is refused when the template
is saved, with its position); foobar2000's optional group (a block that disappears when a field
in it is empty) instead of `$if`; beets' first-matching rule per kind of release instead of
conditionals inside the path. The result is a small grammar parsed once into a typed tree
(design §Template).

## 8. lofty-rs (MIT OR Apache-2.0): what it writes and what it loses
chorus already reads with lofty 0.26 (`crates/chorus-services/src/{scanner,rawtags,art}.rs`):
the generic `lofty::tag::Tag` view drops every key that has no `ItemKey`, so `rawtags.rs` reads
each container's **native** tag types instead. The write path has the same split.

| Topic | lofty 0.26 behaviour (read in its source) | Consequence for chorus |
|---|---|---|
| Generic vs native | `Tag` → native conversion keeps only mapped items | **Write through the native types** (`Id3v2Tag`, `VorbisComments`, `Ilst`, `ApeTag`): read the native tag, change only the planned items, save it. Never round-trip a file through `Tag` |
| Unknown ID3v2 frames | kept as `BinaryFrame` (there is a `binary_frame.rs` item type) | unknown frames survive a native write; proved per format by a round-trip test |
| ID3v2 version | writes v2.4; `WriteOptions::use_id3v23(true)` writes v2.3 | a choice, see design open question 3 |
| Text encodings | `lossy_text_encoding` **defaults to true**: characters a format can't hold become `?` | **set to false**: a write that would lose characters fails instead |
| Field length | `implicit_truncation` **defaults to true** (ID3v1's 30-byte fields) | **set to false**: refuse instead of truncating |
| Other tags | `remove_others` defaults to false | keep false: an ID3v1 or APE tag beside the ID3v2 stays |
| Read-only items | `respect_read_only` defaults to true (APE) | keep true |
| FLAC padding | the writer does not reuse an existing `PADDING` block yet (a `TODO` naming lofty issue 445 in `flac/write.rs`); it adds one when none exists | every FLAC tag write rewrites the file; acceptable because we write to a temporary copy anyway (§9) |
| MP4 | reuses surrounding `free` atoms when the new `ilst` fits; otherwise rewrites and fixes chunk offsets | fine; verified by the audio-payload check |
| Ogg Vorbis / Opus | the comment header is its own packet; a size change re-pages the stream | the whole file is rewritten; page CRCs and sequence numbers change, so verification compares **packets**, not bytes |
| Pictures | native tags keep their pictures; Ogg pictures are `METADATA_BLOCK_PICTURE` inside the comments | keep pictures unless the plan changes them; a removed picture's bytes go to the backup store (design §Backups) |
| In place | `save_to(&mut file)` edits the handle it is given | we hand it a **temporary copy**, never the original |
| Timestamps | lofty does not touch mtime; writing changes it | intended: tools that compare size and mtime must see the change |

lofty supports writing every format in the owner's library (the measured mirror is Ogg Vorbis and
Opus only; the full library adds FLAC rips and some MP3). Formats lofty can read but chorus has no
copy of (DSF, WMA) are refused by the writer until a test covers them.

## 9. Writing a file safely
- **POSIX `rename(2)` is atomic** within one file system: a reader sees the old file or the new
  one, never a half-written one. Across file systems it fails with `EXDEV`.
- **Durability needs fsyncs:** write the temporary file, `fsync` it, `rename` it over the
  original, then `fsync` the **directory** so the rename itself survives a power cut (the ext4
  delayed-allocation discussion of 2009 on LWN; Dan Luu's "Files are hard"; SQLite's and
  PostgreSQL's own write paths do exactly this). chorus' playlist mirror (`write_atomic` in
  `playlist_files/sync.rs`) does temp + rename today but no fsync: the design adds it to the one
  shared helper.
- **Crates:** `tempfile` (MIT/Apache) `NamedTempFile::persist` does temp + rename in the same
  directory; `atomicwrites` adds the directory fsync. Either fits behind our helper; the helper
  itself is a few lines, so the design writes it (it must take the `LibraryWrite` token, which a
  crate can't).
- **Detecting that someone else changed the file:** compare size and mtime with the last scan
  (cheap), then the raw-tag hash after re-reading (exact for tags). Many editors (Mp3tag, Picard)
  don't check at all and silently overwrite an outside change.
- **Ownership and permissions:** a temporary copy is created with the server's umask; copy the
  original's mode (and owner when running as root) before the rename, or a shared library ends up
  with files other users can't read.

## 10. How others journal and undo
| Tool | Undo of tag writes | Undo of moves | Where the log lives |
|---|---|---|---|
| Picard | no (only before saving) | no | — |
| beets | no | no | the DB holds only the new path |
| Mp3tag, puddletag | yes, the session's last operations | yes, in the session | memory |
| f2, brename, nomino | — | yes, the last run | a file beside the tool |
| Lidarr / Sonarr (GPL-3.0) | no | rename preview, no undo | history table shows the old path |
| MusicBrainz | every edit revertible | — | the edit history |
| chorus today | — | — | `event` + typed undo log (merges, edits, settings), the per-user and per-playlist journals |

**What we take:** chorus' own journal (one event per apply, a typed undo, refusal when the
state changed since), extended with an **intent log written before the first file is touched**
so a crash in the middle is finished or rolled back at the next start (design §Crash safety).
That is stronger than every tool above, and it is the owner's explicit requirement.

## 11. Licences
| Project | Licence | Use |
|---|---|---|
| Picard | GPL-2.0-or-later | mapping table restated; port allowed (owner) but not needed |
| mutagen (Picard's and beets' tag library) | GPL-2.0-or-later | behaviour reference only; we use lofty |
| beets, mediafile | MIT | path-format and move design |
| Mp3tag | proprietary freeware | inspiration only |
| foobar2000 title formatting | proprietary | inspiration only (the `[ ]` optional group) |
| puddletag | GPL-3.0 | inspiration |
| Kid3 | GPL-2.0-or-later *(check at build)* | inspiration |
| Lidarr | GPL-3.0 | naming-token form, rename preview |
| f2, brename | MIT | conflict categories, dry-run default, undo log |
| nomino | MIT/Apache *(check at build)* | undo via a map |
| lofty | MIT OR Apache-2.0 | dependency (already) |
| tempfile | MIT OR Apache-2.0 | candidate dependency |
| deunicode | BSD-3-Clause *(check at build)* | candidate for the `ascii` filter |

No code is copied; everything above is design and behaviour. CREDITS.md lists them under
"Designs learned from".

## 12. The owner's library, measured (read-only)
Measured on 2026-12-11 on the laptop mirror of the owner's library (only paths listed; tags from a
copy of an earlier scan database; nothing in the library opened for writing):
- **2,747 audio files** on disk; 2,738 in the scan (the other 9 are a downloader's hidden
  in-progress folder and one fresh re-download). Formats: 1,950 Ogg Vorbis, 788 Opus. 228 files
  carry MusicBrainz ids (the CD rips).
- **Sidecars:** 2,257 `.lrc` files next to an audio file with the same stem (82 % of the audio),
  87 `.txt` lyrics with the same stem, 730 `cover.png` folder images, 39 `.m3u8` and 27 `.jspf`
  playlists. A renamer that forgot sidecars would orphan most of the lyrics.
- **Top folders:** `Spotify/Tracks` (1,900 files) and `YTMusic/Tracks` (521) come from two
  downloaders and share one layout; `OSTs` (272), `CDs` (38) and `Downloads` (7) are named by
  hand.
- **The layout of the two downloader trees:**
  `<tree>/Tracks/<album artist>/[<year>] <album>/<album> - <album artist> - <track> - <title>.<ext>`
  (the track part is left out when the file has no number). The design's default template
  reproduces **2,336 of 2,738 files exactly (85.3 %)**: 2,336 of the 2,421 downloader files
  (96.5 %; Spotify 1,892 of 1,900, YouTube Music 444 of 521) and none of the 317 hand-named files,
  which the default leaves where they are. The exceptions are listed in the design
  (§The default template, measured).
- **Soundtracks:** the hand-made `OSTs/` folder groups by the work's title, not by composer.
  Inside the Spotify tree, soundtracks sit under their album artist, which Spotify sets to the
  composer for 7 of the 18 albums titled as soundtracks (Ennio Morricone, Kensuke Ushio, Shiro
  Sagisu, Christopher Larkin, Lorien Testard, Greg Edmonson, Dabu); no file in the mirror has a
  `COMPOSER` tag.
- **Characters:** 75 paths contain `:` and 44 contain one of `?*<>|"\`; the longest file name is
  204 bytes and the longest relative path 364 bytes. A Windows-safe sanitiser would rename those
  119 files, so the default profile is POSIX (design open question 4).

_Written in session-013 — 2026-12-11 (prior art for the tag writer, renamer and reorganiser; the owner's layout measured)._
