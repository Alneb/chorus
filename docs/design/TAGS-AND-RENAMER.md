# Tag writer, renamer and folder reorganiser

**Status: design (session 013). Built (session 020): the tag table and the safe write of one file (`chorus_domain::tags`, `chorus-services/src/library_files/`); preview, write and undo over the API and on the web edit page.** Umbrella gaps: the tagger [G-134] and the
library reorganisation [G-135]; this document's own gaps are G-190–G-199 (§Build plan). Prior art
and the measurements behind the defaults: [research/15](../research/15-tag-writing-renaming.md).

## The owner's decisions (2026-12-11, restated)
1. **chorus may write to the library.** "The read-only was for the tests": read-only stays as an
   option (tests, demos), and `chorusd serve --read-only-library` locks it until a restart
   without the flag (SETTINGS.md §Slice 5).
2. **The tag writer is never automatic.** Manual only, through the API and the UI. This replaces
   the session-005 rule "tag writes automatic when sure" for everything that touches a file: the
   learned scorer of M5 may *propose* tag changes (the review inbox), a person applies them.
3. **Tags follow Picard's mapping:** ID3v2.4, Vorbis comments, MP4 atoms; MusicBrainz ids;
   multi-value artists; ISRC; release type and the rest of Picard's documented table.
4. **Renamer and folder reorganiser:** manual, with a dry-run preview, journaled and undoable,
   driven by a configurable template in the Picard/beets style whose **default reproduces the
   owner's current layout** (soundtracks under their composer).
5. **Playlist file writes are automatic, behind a settings toggle** (on: chorus writes the
   `.m3u8` files whenever a playlist changes).

Older decisions that still hold: files are authoritative for what tags can hold, the database
adds what they can't (session 005); every raw tag version is kept, including outside changes
(`file_tags`); file paths and top folders are data, not identity (session 009, "eventually we
will recreate the dir structure"); library-wide changes need the `curate` scope (session 006).

## What exists today
- **The scanner only reads** (`chorus-services/src/scanner.rs`): walk → diff by size + mtime →
  read with lofty → identify → sweep. A file that vanished is marked missing and its recording
  hidden, never deleted. A file moved by hand is, today, a missing file plus a new one.
- **Raw tags** of every file, every version, in `file_tags` (`rawtags.rs`: native Vorbis, ID3v2,
  MP4, APE readers, because lofty's generic `Tag` drops unknown keys).
- **Manual edits** (MANUAL-EDITS.md) change the database only: an override column plus a
  `user_override` lock, renames as `user` aliases, one undoable journal event per field.
- **The one write gate:** `chorus_services::library_writes::permit` hands out a `LibraryWrite`
  token only when the library is writable; every function that writes under a library directory
  takes `&LibraryWrite`. Today only the playlist mirror holds one. Its `write_atomic` does temp +
  rename but **no fsync** (fixed by the shared helper below).
- **The journal** (`event`) already allows the kinds `tag_write` and `file_move`; nothing writes
  them yet.
- **Download name patterns** (built, session 020): `chorus_domain::naming` is the first slice of the
  template grammar (G-193), used for the `download_pattern` server setting and the Downloads queue
  (DISCOVERY.md §7). It parses fields `source`, `albumartist`, `artist`, `album`, `title`, `year`,
  `disc`, `track`, `genre`; conditional groups `[…]` drop when every field inside is missing;
  numbers pad as `{track:02}`; `[...]` without a field is refused; `SafeName` makes each folder and
  stem portable (FAT/Windows-safe, UTF-16 limits with a cut `…`, no `.`/`..`, reserved names). The
  default reproduces the downloader trees' layout:
  `{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}`. The full template
  grammar (filters, saved templates, rules, preview/apply of moves) remains G-193/G-194/G-197.

## Data flow: the database, the file, and who wins
```
                 PATCH /api/library/…  (MANUAL-EDITS: DB only, locks)
   person ──────────────────────────────────────────────► library DB
     │                                                        │  "file differs from library"
     │  POST /api/tag-writes/previews  (explicit values,      ▼   (a per-file diff)
     │   or "the library's values for these songs")      TagPlan (typed, per file)
     │                                                        │
     │  POST /api/tag-writes  {preview, plan_hash}            ▼
     └──────────────────────────────────────────► write file safely ─► re-read raw tags
                                                              │        (file_tags row with the event)
                                                              ▼
                                                  reindex that one file through the scanner's
                                                  own path (locks still win) ─► journal event
```
- **Two separate acts.** A manual edit fixes the library (instant, DB only, locked so a rescan
  keeps it). Writing tags puts values into files (only when asked, previewed first). Neither
  triggers the other; doing both is one click in the UI ("save and write to the files").
- **Where a plan's values come from** (`TagPlanSource`, an enum):
  - `Explicit`: the person typed values for some fields of some files (Mp3tag style, several
    files at once; a field left as "keep" is not in the plan);
  - `Library`: "write the library's values" for songs, editions or albums: the mapped fields are
    filled from the database (the printed names on that edition, the overrides, MBIDs, ISRCs,
    release facts), so a manual edit or a MusicBrainz match reaches the files.
- **After a write**, the file's new raw tags are recorded (`file_tags`, with the event id) and the
  file goes through the scanner's single-file path (`reindex`: read → identify), so the database
  follows the file exactly as a scan would; `user_override` locks still win over the new tags.
  The new size and mtime are stored in the same transaction, so the next scan doesn't re-read it.
- **"File differs from library"** is computed, never stored: for a file, the library's values per
  mapped field next to the file's current values. The tag editor shows three columns (library,
  file, new) and the TUI marks songs whose files disagree.
- **A minimal diff.** Only the planned fields change. Every other item of every tag in the file
  stays byte for byte: unknown frames, Spotify's `spotifyid`, pictures, other tag blocks (ID3v1,
  APE). An existing Vorbis key keeps its spelling (`artist` stays lower-case in the downloader
  files); a new key is written upper-case, as Picard does.

## The mapping (Picard-compatible)
`chorus_domain::tags::TagField` is an enum; `fn native(self, TagFormat) -> Option<NativeKey>` is
one exhaustive `match`, so a field without a mapping for a format is a compile error, and
"this format can't hold this field" is an explicit `None` (the preview says so, nothing is
written). `TagFormat` = `Id3v24 | Id3v23 | Vorbis | Mp4 | Ape`. Values are typed
(`TagValue::{Text, Texts, Number { n, total }, Date(PartialDate), Mbid, Isrc, Flag, Picture}`),
never bare strings. Reference: Picard's "Tag Mapping" appendix; entries marked *(check)* are
re-read against it when the table is written.

| Field | ID3v2.4 | Vorbis comments (FLAC, Ogg, Opus) | MP4 | Values | Filled by `Library` from |
|---|---|---|---|---|---|
| Title | `TIT2` | `TITLE` | `©nam` | one | the track's printed title |
| Artist (printed credit) | `TPE1` | `ARTIST` | `©ART` | one | the track's credit as printed |
| Artists (names) | `TXXX:ARTISTS` | `ARTISTS` | `----:ARTISTS` | many | the credit's parts |
| Artist sort | `TSOP` | `ARTISTSORT` | `soar` | one | artists' sort names |
| Album | `TALB` | `ALBUM` | `©alb` | one | the edition's printed title |
| Album sort | `TSOA` | `ALBUMSORT` | `soal` | one | — (only explicit) |
| Album artist | `TPE2` | `ALBUMARTIST` | `aART` | one | the edition's credit as printed |
| Album artist sort | `TSO2` | `ALBUMARTISTSORT` | `soaa` | one | sort names |
| Title sort | `TSOT` | `TITLESORT` | `sonm` | one | — (only explicit) |
| Track number / total | `TRCK` `n/t` | `TRACKNUMBER`, `TRACKTOTAL` (+ `TOTALTRACKS` when present) | `trkn` | number | the track's position, the disc's track count |
| Disc number / total | `TPOS` `n/t` | `DISCNUMBER`, `DISCTOTAL` (+ `TOTALDISCS` when present) | `disk` | number | the medium's position, the edition's media count |
| Disc subtitle | `TSST` | `DISCSUBTITLE` | `----:DISCSUBTITLE` | one | the medium's title |
| Date | `TDRC` | `DATE` | `©day` | date | the edition's date |
| Original date | `TDOR` | `ORIGINALDATE` | `----:ORIGINALDATE` | date | the album's first release date |
| Original year | `TXXX:originalyear` | `ORIGINALYEAR` | `----:ORIGINALYEAR` | year | the same, year only |
| Release type | `TXXX:MusicBrainz Album Type` | `RELEASETYPE` | `----:MusicBrainz Album Type` | many | primary + secondary types |
| Release status | `TXXX:MusicBrainz Album Status` | `RELEASESTATUS` | `----:MusicBrainz Album Status` | one | the edition's status |
| Release country | `TXXX:MusicBrainz Album Release Country` | `RELEASECOUNTRY` | `----:MusicBrainz Album Release Country` | one | the edition's country |
| Media | `TMED` | `MEDIA` | `----:MEDIA` | one | the medium's format |
| Label | `TPUB` | `LABEL` | `----:LABEL` | many | `release_label` |
| Catalogue number | `TXXX:CATALOGNUMBER` | `CATALOGNUMBER` | `----:CATALOGNUMBER` | many | `release_label` |
| Barcode | `TXXX:BARCODE` | `BARCODE` | `----:BARCODE` | one | the edition's barcode |
| ISRC | `TSRC` | `ISRC` | `----:ISRC` | many | the recording's ISRCs |
| Script, language | `TXXX:SCRIPT`, `TLAN` | `SCRIPT`, `LANGUAGE` | `----:SCRIPT`, `----:LANGUAGE` | one | the edition |
| Composer | `TCOM` | `COMPOSER` | `©wrt` | many | credit roles (M4) |
| Lyricist | `TEXT` | `LYRICIST` | `----:LYRICIST` | many | credit roles |
| Conductor | `TPE3` | `CONDUCTOR` | `----:CONDUCTOR` | many | credit roles |
| Remixer | `TPE4` | `REMIXER` | `----:REMIXER` | many | credit roles |
| Performer (instrument) | `TMCL` pairs | `PERFORMER=Name (instrument)` | — *(check)* | many | credit roles |
| Producer, engineer, mixer, arranger, DJ-mixer | `TIPL` pairs | `PRODUCER`, `ENGINEER`, `MIXER`, `ARRANGER`, `DJMIXER` | `----:<ROLE>` | many | credit roles |
| Work, movement | `TXXX:WORK` *(check)*, `MVNM`, `MVIN` | `WORK`, `MOVEMENTNAME`, `MOVEMENT`, `MOVEMENTTOTAL` | `©wrk`, `©mvn`, `©mvi`, `©mvc` | one | `recording_work` (M4) |
| Grouping | `TIT1` *(check: GRP1)* | `GROUPING` | `©grp` | one | — (only explicit) |
| Genre | `TCON` | `GENRE` | `©gen` | many | the curated genres [G-057] |
| Mood, BPM, key | `TMOO`, `TBPM`, `TKEY` | `MOOD`, `BPM`, `KEY` | `----:MOOD`, `tmpo`, `----:KEY` | one | — (only explicit) |
| Compilation | `TCMP` | `COMPILATION` | `cpil` | flag | the album's type |
| Comment | `COMM` | `COMMENT` | `©cmt` | one | — (only explicit) |
| Copyright, encoded by | `TCOP`, `TENC` | `COPYRIGHT`, `ENCODEDBY` | `cprt`, `©too` | one | — (only explicit) |
| Lyrics (unsynced) | `USLT` | `LYRICS` | `©lyr` | one | the synced-lyrics work (phase C) decides |
| MusicBrainz recording id | `UFID:http://musicbrainz.org` | `MUSICBRAINZ_TRACKID` | `----:MusicBrainz Track Id` | one | the recording's MBID |
| MusicBrainz track id | `TXXX:MusicBrainz Release Track Id` | `MUSICBRAINZ_RELEASETRACKID` | `----:MusicBrainz Release Track Id` | one | the track's MBID |
| MusicBrainz release id | `TXXX:MusicBrainz Album Id` | `MUSICBRAINZ_ALBUMID` | `----:MusicBrainz Album Id` | one | the edition's MBID |
| MusicBrainz release group id | `TXXX:MusicBrainz Release Group Id` | `MUSICBRAINZ_RELEASEGROUPID` | `----:MusicBrainz Release Group Id` | one | the album's MBID |
| MusicBrainz artist ids | `TXXX:MusicBrainz Artist Id` | `MUSICBRAINZ_ARTISTID` | `----:MusicBrainz Artist Id` | many | the credit's artists |
| MusicBrainz album artist ids | `TXXX:MusicBrainz Album Artist Id` | `MUSICBRAINZ_ALBUMARTISTID` | `----:MusicBrainz Album Artist Id` | many | the edition credit's artists |
| MusicBrainz work id | `TXXX:MusicBrainz Work Id` | `MUSICBRAINZ_WORKID` | `----:MusicBrainz Work Id` | many | works (M4) |
| MusicBrainz disc id | `TXXX:MusicBrainz Disc Id` | `MUSICBRAINZ_DISCID` | `----:MusicBrainz Disc Id` | one | the medium (M13) |
| AcoustID id | `TXXX:Acoustid Id` | `ACOUSTID_ID` | `----:Acoustid Id` | one | fingerprints (M4) |
| Loudness | `TXXX:REPLAYGAIN_*` | `REPLAYGAIN_*`; Opus: `R128_TRACK_GAIN`, `R128_ALBUM_GAIN` (RFC 7845, Q7.8 dB) | `----:REPLAYGAIN_*` | one | ReplayGain [G-010] |
| Cover | `APIC` | FLAC `PICTURE` block; Ogg `METADATA_BLOCK_PICTURE` | `covr` | many | the art the person picks |

- **ID3v2.3** (answered: always 2.4, so only for *reading* 2.3 files before they are upgraded): `TDRC` becomes `TYER` + `TDAT`, `TDOR` becomes
  `TORY` (year only), `TMCL`/`TIPL` become `IPLS`, `TSST`/`TMOO` become `TXXX`, and a multi-value
  text frame is joined with `/` (Picard's default separator) since 2.3 has no NUL-separated values.
- **APEv2** (Monkey's Audio, WavPack, Musepack): Picard's APE names, mostly the Vorbis key, a few
  in mixed case (`Album Artist`, `Track`, `Disc`, `Year`) *(check)*.
- **Track and disc totals in Vorbis:** both spellings (`TRACKTOTAL` and `TOTALTRACKS`) exist in the
  wild; the writer updates whichever the file already has and writes `TRACKTOTAL`/`DISCTOTAL`
  when it has neither (Picard's choice *(check)*).
- **Written: chorus' own id** (answered, open question 6): `CHORUS_RECORDING_ID` (a Vorbis
  comment, `TXXX:CHORUS_RECORDING_ID` in ID3, `----:org.chorus:recording_id` in MP4), so moves done
  outside chorus are followed by id; content matching [G-195] stays the fallback for files without one.

## Writing a file safely
One function, `chorus_services::library_files::rewrite_tags(&LibraryWrite, …)`, for every tag
write (and the undo of one). Each step is logged by name; a failure stops that file with a typed
`WriteRefusal`, never a half-written file.

1. **Precondition: the file is what we last saw.** The file's size and mtime must equal the
   database's fingerprint, and its raw tags, re-read now, must hash to the latest `file_tags`
   row. Otherwise: `WriteRefusal::Changed` ("the file changed since the last scan: rescan it
   first"), never a silent overwrite of someone else's edit. A missing file is `Missing`.
2. **Space:** `statvfs` on the file's directory must show the file's size plus 1 MiB free
   (`NoSpace`).
3. **Temporary copy** in the same directory: `.<name>.chorus-<event uuid>.tmp` (hidden, and not an
   audio extension, so no scanner picks it up), created with the original's permission bits (and
   owner when chorusd runs as root).
4. **Write into the copy** with lofty's native tag type for the container, changing only the
   planned items. `WriteOptions`: `lossy_text_encoding(false)` (a character the format can't hold
   is `WouldLoseCharacters`, never a `?`), `implicit_truncation(false)` (`TooLong`, never a cut
   field), `remove_others(false)`, `respect_read_only(true)`, `use_id3v23(false)` (answered: always 2.4),
   padding 4 KiB.
5. **Verify the copy before it replaces anything:**
   - re-read its raw tags (`rawtags.rs`): every planned field holds the planned value, and every
     other item of every tag is unchanged (the raw JSON minus the planned keys is identical);
   - the audio is untouched: the same codec, duration, sample rate, channels and bit depth, and
     the same **audio payload hash** (blake3 over the audio frames: FLAC frames after the
     metadata blocks, MPEG frames between the ID3v2 tag and any ID3v1/APE tag, MP4 `mdat`, Ogg
     packets other than the comment header, since a re-paged Ogg changes page bytes but not
     packets). A mismatch is `VerifyFailed`, and the copy is deleted.
6. `fsync` the copy, `rename` it over the original, `fsync` the directory.
7. **Commit** in one database transaction: the new size and mtime, a `file_tags` row carrying the
   event id, the event's per-file entry marked done; then `reindex` the file.
8. **mtime is not preserved** (unlike Picard's option): Syncthing and other tools notice a change
   by size and mtime, and the owner syncs the library.

**Backups (open question 5, answered).** Default `tags`: the text tags before a write are already in
`file_tags` (every version ever seen), so the journal points at those rows instead of copying them; and every picture the write removed or replaced is kept by content hash in a backup store
**beside the database** (`<db dir>/backup/pictures/`, never in the library), held while its event
can still be undone. Option `file`: a full copy of each original under `<db dir>/backup/files/`,
size-capped, oldest undoable events first to go. Option `none` refuses picture removals (they
couldn't be undone).

**Shared helper.** The fsync'd temp-and-rename moves into one `library_files::replace_atomic`,
which the playlist mirror's `write_atomic` then calls too, so every writer under a library
directory gets the same durability [G-191].

## The journal and undo
**Every apply is one journal event** (`tag_write` or `file_move`), actor `user:<id>`, with a typed
payload and undo, like merges and manual edits, listed by `/api/history?kind=…` and undone by
`POST /api/history/{event}/undo`.

**An intent log, written before the first file is touched** (crash safety). New tables (a
pre-deploy edit of `0001_schema.sql`, allowed until the first deploy):
- `library_op(id, uuid, kind 'tag_write'|'file_move'|'undo', state 'planned'|'running'|'done'|
  'stopped'|'rolled_back', event_id, plan_hash, template, created_at, created_by, expires_at)`;
- `library_op_item(op_id, seq, file_id, from_dir, from_path, to_dir, to_path, before_fp,
  after_fp, before_tags_hash, after_tags_hash, sidecar_of, state 'planned'|'done'|'skipped'|
  'refused', refusal)`.

A preview is a `planned` op (that is where the plan lives); apply turns it `running`, and each
item is marked `done` in the same transaction that records its database change. **At start**,
`chorusd serve` looks for `running` ops: for each item not marked done it inspects the disk (the
temp file, the source, the target, by fingerprint) and either finishes the item (the rename
happened, the database didn't follow: commit it) or rolls it back (delete the temp file, leave the
source). Then the op is `stopped` with a report, and the person sees it in the journal. In
read-only mode recovery can't touch the disk: it logs the op and leaves it `running`.

**Undo** is a new plan, the inverse of the event's done items, with the same preconditions:
- a tag write's undo writes each file's "before" values back, refused for a file whose written fields
  no longer say what was written (someone changed them since; other fields don't matter);
- a move's undo moves each file (and its sidecars) back, in reverse order, refused when the file
  isn't at its new place as it was moved or as the library knows it since (tags written after the move
  don't keep it there), or its old place is taken.

All of an event's files are checked first; if any is refused, nothing happens and the answer
lists them (409). `?files=<uuid>,…` undoes only some of them. The undo is itself an event, so
undoing it redoes (as in MANUAL-EDITS.md). Undo also goes through `permit`.

## The template

> **As built (2026-12-22, `chorus_domain::path_rules`).** The rules below, with the paths written in
> the name-pattern language downloads already use (`chorus_domain::naming`), so there is one language
> and not two: `[…]` instead of `<…>`, `{track:02}` instead of `{track|pad(2)}`, `\[` for a bracket.
> Conditions: `always`, `root in […]`, `root is "…"`, `type is`, `codec is`, `path has "…"`,
> `compilation`, `multi_disc`, with `and`, `or`, `not` and `( )`. Names are made safe as downloads'
> are. One set of rules is saved, as the server setting `path_rules`. Routes: `/api/moves`,
> `/api/moves/rules`, `/api/moves/rules/check`, `/api/moves/{id}`, `…/apply`, `…/undo`.
A small grammar, parsed once into a typed tree when it is saved, never interpreted as text at
render time. An unknown field or filter is a parse error with its position; a field can't be
misspelt into an empty folder.

```
rules      := rule+                       first matching rule wins
rule       := "when" condition ":" action
action     := "keep"                      leave the file where it is
            | "path" template             relative to the file's own library directory
template   := segment ("/" segment)*      the file's extension is appended, never templated
segment    := piece+
piece      := literal                     any text except { } < > / (escape with \)
            | "{" field ("|" filter)* "}"
            | "<" piece+ ">"              optional group: dropped when a field inside is empty
condition  := "always" | "root in" list | "type is" release_type | "compilation"
            | "multi_disc" | "provenance is" provenance | condition "and" condition | "not" condition
```
- **Fields** (`enum Field`): `album`, `albumartist` (the edition's credit as printed), `artist`
  (the track's credit as printed), `title`, `track`, `tracktotal`, `disc`, `disctotal`,
  `disc_subtitle`, `year`, `original_year`, `date`, `release_type`, `composer`, `filed_under`
  (below), `genre`, `label`, `catalognumber`, `media`, `country`, `edition` (the edition's
  disambiguation: only rendered when two editions would share a folder, like beets' `%aunique`),
  `root` (the copy's current top folder: `Spotify`, `YTMusic`…), `provenance`, `codec`.
- **Filters** (`enum Filter`): `first` (the first name of a credit), `pad(n)`, `upper`, `lower`,
  `ascii` (transliterate), `trunc(n)`, `initial` (first letter, for A–Z folders), `sort` (sort
  name), `or(field)` (fallback), `main` (the artist's main name instead of the printed one: what
  a merge or MusicBrainz says, e.g. one spelling of King Gizzard).
- **`filed_under`** is the owner's rule as a field: a soundtrack (secondary type `soundtrack`)
  with a known composer credit → the first composer; a compilation → "Various Artists";
  otherwise the first album artist as printed.
- **Rendered from the library model**, not straight from the tags: the printed names per
  edition (`release_credit` as credited), the overrides and aliases a person set. For a file
  scanned from its tags and never edited, the printed names *are* the tags, so the template
  reproduces tag-based layouts (checked by the measurement below).
- **Sanitiser profiles** (`enum Sanitiser`, open question 4; answered: `portable` is the default): `posix` replaces `/` with a space and
  removes NUL and control characters, strips leading dots (no hidden files) and surrounding
  spaces, refuses `.`/`..`; `portable` also replaces `<>:"|?*\` with `_`, trims trailing dots and
  spaces and suffixes Windows' reserved names (`CON`, `NUL`…). Every component is cut to 255
  bytes at a character boundary, keeping the extension, and the preview flags it.
- **Several named templates** can be saved (a server setting holding a list; one is the
  default); a preview may also take an inline template to try one without saving.

### The default template, measured
```
when root in ["Spotify", "YTMusic"]:
  path {root}/Tracks/{filed_under}/<[{year}] >{album}/{album} - {filed_under} - <{track} - >{title}
when always:
  keep
```
Measured on the laptop mirror of the owner's library (research/15 §12; 2,738 scanned audio
files, tags from a copy of an earlier scan database, paths listed read-only), comparing each
file's rendered path with its current one:

| Part of the library | Files | Reproduced exactly | |
|---|---:|---:|---:|
| Spotify tree | 1,900 | 1,892 | 99.6 % |
| YouTube Music tree | 521 | 444 | 85.2 % |
| Both downloader trees | 2,421 | 2,336 | 96.5 % |
| `OSTs`, `CDs`, `Downloads` (named by hand; `keep`) | 317 | 0 by the template, all kept | — |
| **All** | **2,738** | **2,336** | **85.3 %** |

With the `keep` rule, applying the default would leave **2,653 files (96.9 %) where they are** and
propose moving 84, with 1 refused. The exceptions, by cause:
- **Spotify (8):** 6 files of one Silver Mt. Zion album whose names the downloader cut in the
  middle of the album title ("…Grace T. Zion - 5 - …"); 1 file with a zero-padded track number
  (`01`); 1 file whose tags are empty (named " -  -  - .ogg": refused, missing fields).
- **YouTube Music (77):** 32 zero-padded track numbers (an older downloader version); 17 file
  names that list several artists ("Carolina Durante, Amaia") or dropped `?`/`:`; 15 album
  folders with a full date as the year (`[20210331]`), a dropped `?` or different capitals than
  the tag; 11 artist folders spelt differently from the album-artist tag (King Gizzard's "&" /
  "and" / "And" variants); 2 with `:` written as `_`.
- **Soundtracks:** the downloader trees already file soundtracks under the album artist, which
  Spotify sets to the composer for 7 of the 18 albums titled as soundtracks (Ennio Morricone,
  Kensuke Ushio, Shiro Sagisu…); `filed_under` keeps those. No file in the mirror has a
  `COMPOSER` tag, so the composer rule changes no measured path today. The hand-made `OSTs/`
  folder (272 files, 10 albums) is grouped by the work's title, not by composer, and its album
  artist tags are a placeholder name or empty for 7 of its 10 albums: `keep` leaves it alone,
  and filing it under composers is the owner's call (open question 1).
- A per-folder rule for `CDs` (`{albumartist} - {album}/{track|pad(2)} - {title}`) reproduced only
  8 of 38 files (the multi-disc box set uses hand-named disc folders), so the default keeps it.

These numbers become a regression test: the default template over a recorded (path, tags) list
of the owner's library must keep reproducing at least 2,336 files [G-193].

## The dry-run preview
Nothing moves and nothing is written without a preview first: the apply call takes the
preview's id and hash.

```
POST /api/moves/previews                       scope curate
{ "scope": {"everything": true} | {"dir": "<uuid>"} | {"releases": ["<uuid>", …]} | {"copies": [...]},
  "template": "<name>" | {"inline": "<rules text>"} }        default: the saved default template
→ 201 { "preview": "<uuid>", "plan_hash": "<hex>", "expires_at": …,
        "summary": { "unchanged": 2653, "move": 84, "refused": 1,
                     "by_refusal": { "missing_field": 1 } , "sidecars": 140, "playlists": 2 } }

GET /api/moves/previews/{id}?status=move|refused|unchanged&after=<seq>&limit=200
→ { "items": [ { "seq": 17, "copy": "<uuid>", "from": "YTMusic/Tracks/…/… - 01 - Alien Metal.opus",
                 "to": "YTMusic/Tracks/…/… - 1 - Alien Metal.opus", "status": "move",
                 "sidecars": [ { "from": "….lrc", "to": "….lrc" } ] },
               { "seq": 18, "copy": "<uuid>", "from": "…", "status": "refused",
                 "refusal": { "kind": "missing_field", "field": "title" } } ],
    "next": 18 }

POST /api/moves  { "preview": "<uuid>", "plan_hash": "<hex>" }     scope curate, needs a write permit
→ 202 { "op": "<uuid>" }       progress on the events socket and GET /api/moves/{op}
→ 409 when the library is read-only (naming the setting or the --read-only-library lock),
      or when the plan is stale: a file in it changed since the preview (re-preview)
```
Tag writes have the same shape: `POST /api/tag-writes/previews` with `{ "files"|"songs"|
"releases": [...], "source": {"explicit": [{ "field": "album", "values": ["…"] }]} |
{"library": true} }` → per file `changes: [{ field, before, after }]` or a refusal
(`format_cannot_hold`, `would_lose_characters`, `unsupported_format`, `changed_since_scan`); then
`POST /api/tag-writes { preview, plan_hash }`.

**Refusals are typed** (`enum MoveRefusal`, after f2's conflict list): `MissingField(Field)`,
`TargetExists`, `PlannedTwice { with: seq }`, `CaseCollision { with }`, `TooLong`,
`SourceChanged`, `SourceMissing`, `SidecarConflict`, `CueSheet` (a file with a CUE sheet moves only
with its sheet rewritten: refused for now). **A preview expires** after an hour, or at apply time
when the plan hash no longer matches the files' current fingerprints and paths.

## Collisions and ordering
- **Two sources, one target** (two copies of a song in the same format and folder; two editions
  rendering the same folder): both refused, and the preview suggests adding `{edition}` or
  `{codec}`. Never `.1` suffixes.
- **A target that exists** and isn't itself moving away: refused.
- **Case and Unicode:** targets are compared case-folded and NFC-normalised, since the library is
  synced to devices whose file systems fold case, and macOS writes NFD names.
- **Chains and swaps** (A→B while B→C; A↔B): moves are ordered so every target is free when its
  move runs; a cycle goes through a temporary name in the same directory.

## Cross-device moves
A template renders a path inside the file's own library directory, so most moves are a `rename`.
Two cases cross file systems: a rule that names another library directory (`into "<label>"`,
open question 7) and a directory whose subfolders are separate mounts. `rename` failing with
`EXDEV` falls back to: copy into a temporary name in the target folder → `fsync` → verify the
blake3 of the bytes → set the original's mtime and mode → `rename` into place → `fsync` the
target directory → unlink the source → `fsync` the source directory. The intent log records which
of these steps an item reached, so recovery can finish or undo it.

## Sidecars, covers and playlists
Measured: 82 % of the owner's audio files have an `.lrc` beside them, and every album folder of
the downloader trees has a `cover.png` (research/15 §12).
- **Same-stem sidecars** (`<stem>.lrc`, `<stem>.<lang>.lrc`, `<stem>.txt`) are renamed with their
  audio file, in the same item.
- **Folder files** (`cover.*`, `folder.*`, `front.*`, rip logs, other non-audio files) move with
  the folder when **all** its audio files move to one new folder; when they scatter, folder files
  are copied to each new folder and the originals removed once no audio is left. The preview
  lists every sidecar.
- **Emptied folders** are removed (only when truly empty), bottom-up; the journal records them so
  an undo recreates them.
- **chorus' own playlist files** name songs by relative path: after a move the mirror rewrites
  them on its next pass (immediately after the apply), when playlist writes are on.
- **Other playlist files** that chorus imported (`playlist_file` rows with place `library_dir`,
  e.g. the owner's 39 `.m3u8`) and that name a moved song *(superseded by answer 8: imported playlist files are never written; only chorus' own files are)* were to be rewritten line by line, keeping
  every other line, as part of the same event (their old bytes go to the backup store, so the
  undo restores them). With playlist writes off they are left alone and the preview warns that
  they will break (open question 8).
- **The art cache** is keyed by path, size and mtime, so moved files simply get new entries; the
  old ones age out of its budget.

### Built, and where it differs from the plan above (2026-12-23)
What `library_files::{moves, company, disk}` do. Points marked † are written, not compiled yet.
- **Company** †: a song takes its lyrics. The last song to leave a folder takes the folder's pictures, logs
  and booklets, and those of a folder of scans in it, when all its songs go to one folder. For an album
  in `CD1`, `CD2`… folders this covers what lies above them too. When songs scatter, the files stay.
  The preview names what stays in the old folder.
- **Refused in the preview** †: a folder chorus may not write in, a file where a folder has to be, a disk
  with too little room (only when the move goes to another one), a name that a missing song still holds.
- **Never over a file** †: the rename is `renameat2(NOREPLACE)`, so a file that appears after the preview is
  safe too. Two hard links of one file count as two files.
- **Another disk** †: the copy's folder is synced before the old file goes. A restart removes a left copy only
  while the file it was made of is there; with both whole files there it ends the move.
- **Names that are too long** †: folders are shortened by the folders alone, so an album stays together, and
  the name loses the end of its longest value, the title's last of all.
- **Unknown artist** †: the name that stands in for a missing artist is neither written into a file nor made a
  folder of; a rule that needs the artist refuses the file.
- **Half an undo** †: one that met a file it couldn't change can be asked for again and does the rest.
- **Downloads** †: `when downloaded: as downloads`, the first of the default rules, puts what chorus downloaded
  where a download of it would go now (`downloads::place`, the same code), so a fresh one stays, an album
  spread over two services comes together, and a file named before its number was known gets it. A file its
  owner put in a folder of their own is not `downloaded`; one with ` (2)` in its name stays.
- **Characters** †: `characters keep`, above the rules and the default, leaves a name alone that differs only in
  capitals, in dots at the end or in characters not every disk takes (`:` `?` `"` …), whatever stands for
  them. A song that comes to such a folder joins it instead of making a second one. `characters change`
  makes every name safe on FAT.
- **Circles** (A↔B) are refused, naming the other file, not moved through a third name.

Measured on 2026-12-23 with a scan of silent files that carry a real library's tags (2,743 files):
2,372 stay (317 of them by `keep`), 347 would move, 20 are refused, 4 are of a type chorus doesn't read.
About 250 of the moves only change characters that not every disk takes, capitals or dots at the end.

## The scanner: a move is not a delete and an add
- **chorus' own moves update the file row in place** (`file.dir_id`, `file.path`): its id, its
  copies, its raw tag history, the copy-level locks (`user_override` on the copy), plays pinned to
  the copy and copy pins all stay attached. A rename keeps mtime, so the next scan finds the file
  at its new path with its known size and mtime and has nothing to do.
- **Scans and library ops exclude each other per directory:** a scan of a directory waits while an
  op on it runs and vice versa (one async lock per library directory in `chorus-services`), so a
  scan never sees half a reorganisation and marks moved files missing.
- **Moves made outside chorus** (by hand, Syncthing, another tool) are still a missing file plus
  a new one, which loses copy-level data. Matching them by content (same size and tags hash, or
  the same audio hash when that column is filled [G-058]) and treating the pair as a move is its
  own gap [G-195].
- **The tag writer** reindexes the written file at once (§Data flow), so identity follows the new
  tags in the same request, with the locks applied.

## Read-only mode and permissions
- Previews only read, so they work in read-only mode (useful: "what would the default template
  do?"). Apply and undo take a `LibraryWrite` from `permit`; in read-only mode they answer 409
  naming the setting, or the `--read-only-library` lock, from the one error mapping that already
  covers a refused playlist sync.
- **Scope `curate`** for previews, applies and undos of tag writes and moves (the owner's
  session-006 rule for library-wide changes). **Saving templates** is a server setting:
  `admin`, journaled like the others (`/api/admin/settings` with `path_templates`, typed values).
- The actor of every event is the person; a device key needs `curate` too.

## Playlist file writes: the toggle
- **Built (2026-12-22) [G-196]: the server setting `playlist_files`** (`SettingValue::Flag`, default **on**): on, the mirror
  writes a playlist's `.m3u8`/`.xspf` when it changes; off, chorus writes no playlist file (imports
  still read them). Read-only mode overrides it (no permit, no writes) [G-196].
- **On change, not only on a timer:** the mirror wakes on a playlist change in the change log,
  waits 2 s, so a burst of edits is one write, and writes the playlists that changed (all of them when
  folders changed);
  `playlist_sync_secs` stays as the period of the full pass that also reads outside edits back.
- **Typed, not a magic number:** `playlist_sync_secs = 0` used to mean "paused". The period is now
  1–86400 s; a stored 0 became `playlist_files = off` (migration 0023), and `--playlist-sync-secs 0`
  seeds the same on a first start.

## API routes
| Method | Route | Scope | What |
|---|---|---|---|
| POST | `/api/tag-writes` | `curate` | plan a tag write from the library's values (built) |
| GET | `/api/tag-writes` | `curate` | the newest writes (built) |
| GET | `/api/tag-writes/{id}` | `curate` | state, counts and the files with their changes, paged (built) |
| POST | `/api/tag-writes/{id}/apply` | `curate` + writable | apply the plan whose hash was seen, in the background (built) |
| POST | `/api/tag-writes/{id}/undo` | `curate` + writable | take it back, all files or none (built) |
| POST | `/api/moves/previews` | `curate` | plan a reorganisation (saved or inline template) |
| GET | `/api/moves/previews/{id}` | `curate` | items by status, paged |
| POST | `/api/moves` | `curate` + writable | apply a previewed plan |
| GET | `/api/moves/{op}` | `curate` | progress and result |
| POST | `/api/templates/check` | `curate` | parse a template: errors with positions, or the parsed form |
| GET/PATCH | `/api/admin/settings` (`path_templates`, `playlist_files`, `tag_write_backup`, `id3_version`, `path_sanitiser`) | `admin` | the settings |
| GET | `/api/history?kind=tag_write\|file_move` | `curate` | the journal (exists) |
| POST | `/api/history/{event}/undo[?files=…]` | `curate` + writable | undo (exists; gains `files`) |

Every route lands with its OpenAPI entry, `chorus-wire` DTOs and client-core method in the same
change (the owner's standing rule), and `chorusd` gets the same commands (`chorusd tags
preview|write`, `chorusd moves preview|apply`, `chorusd templates check`) for the CLI parity check.

## Client-core, TUI and web
- **client-core** (`Api`): `copy_tags`, `preview_tag_write`, `tag_write_preview_page`,
  `apply_tag_write`, `preview_moves`, `move_preview_page`, `apply_moves`, `op_progress`,
  `check_template`. All online-only in the mirror parity list (curation is not offline).
- **TUI** [G-198] (with G-133, editing): a **tag editor** on a song or album (fields with library /
  file / new columns, several files at once with "keep" for fields that differ, `w` to preview
  the write); a **write preview** (per file, changed fields old → new; confirm to apply); a
  **reorganise** screen (pick the scope and template, the preview grouped by status with counts,
  refusals explained, confirm to apply, progress); undo from the journal (G-132).
- **Web** [G-199] (phase D): the same three screens, plus the template editor with live check and
  a sample of rendered paths.

## Test strategy
- **Never the real library.** Fixtures are files copied into a scratch directory: a small set of
  the owner's real files, one per tag style (a Spotify-downloader Ogg with `spotifyid`, a
  YouTube Music Opus, a CD rip with MusicBrainz ids and `.lrc`/`cover.png` sidecars, an MP3 with
  ID3v2.3, a FLAC, an M4A), copied by a script from a path the developer gives, plus generated
  files of every lofty-writable format. The test helper refuses a fixture directory inside any
  configured library directory.
- **Round trips, per format:** a no-op write leaves the raw tags identical and the audio payload
  hash identical; each mapped field written reads back with the planned value through `rawtags.rs`
  *and* through lofty's generic view (what other players see); unknown frames and pictures survive.
- **Refusals by mutation:** touch a fixture between preview and apply → `Changed`; a non-Latin-1
  value into ID3v1 → `WouldLoseCharacters`; a full disk (a tiny tmpfs) → `NoSpace`.
- **Crash safety by fault injection:** the file operations go through a small trait (`FsOps`)
  whose test double fails at a chosen step (after the temp write, after the rename, before the
  commit); a restart's recovery must leave every item either done in both disk and database or in
  neither.
- **Template:** parser property tests (render never yields `/` inside a component, an empty
  component, `.`/`..`, or more than 255 bytes); every field and filter rendered; parse errors
  carry positions.
- **The layout regression test:** a recorded list of (relative path, tags) from the owner's
  library, kept outside the public repository and read when present, must keep reproducing the
  measured 2,336 files; a small public sample of it (song and artist names are fine) runs always.
- **Scanner interplay:** apply a move, rescan: no file missing, no new file, every copy, lock and
  play still attached; undo, rescan: the same.
- **Read-only:** the whole library tree is byte-identical after previews, a refused apply and a
  refused undo (extending `chorus-server/tests/read_only.rs`).

## Build plan
| Gap | Slice |
|---|---|
| [G-190] | the typed mapping (`TagField`, `TagFormat`, `TagValue`) and the native read-modify-write over lofty, unknown items kept |
| [G-191] | write safety: preconditions, temp copy, verification (raw tags + audio payload hash), fsync + rename + directory fsync, the shared `replace_atomic` also used by the playlist mirror |
| [G-192] | the intent log (`library_op`, `library_op_item`), start-up recovery, the `tag_write` journal event and its undo |
| [G-193] | the template grammar, fields, filters, sanitiser profiles, saved templates, the default template and the layout regression test |
| [G-194] | the move planner and preview (refusals, ordering, sidecars, playlists), apply with `file_move` events, cross-device moves, undo, the per-directory scan lock |
| [G-195] | the scanner recognises moves made outside chorus by content |
| [G-196] | the `playlist_files` toggle and write-on-change for playlist files |
| [G-197] | the API routes, wire DTOs, OpenAPI, `chorusd` commands and client-core methods above |
| [G-198] | the TUI tag editor, write preview and reorganise screens |
| [G-199] | the web screens and the template editor (phase D) |

**Order:** G-196 is small and stands alone. Then G-190 → G-191 → G-192 → G-197 (tag writes
usable over the API), G-193 → G-194 (moves), G-198 with them; G-195 when audio hashes exist.

## Answered (2026-12-11)
1. **Layout:** no single target is fixed. Either top-level folders by source with the artist tree
   inside each, or one tree by artist. Reorganising is a manual, previewed step, so the choice
   lives in the rules: a rule selects files by a regex or a condition over tags and database
   values (source, provenance, path) and gives them a template. Until the owner writes rules, the
   default template applies only to the two downloader trees.
2. **The 77 YouTube Music inconsistencies:** normalised on the first apply, shown in the preview.
3. **ID3v2:** always 2.4; older tags are upgraded when a file is written.
4. **Sanitiser:** `portable` (FAT/exFAT/Windows-safe), the default. Very long titles are also
   shortened so every path component stays within portable limits (255 bytes per component;
   the cut is at a character boundary, keeps the extension, and adds a short hash only when two
   names would collide).
5. **Backups:** the `file_tags` table already keeps every version of each file's text tags, so it
   is the text backup. The journal adds only what `file_tags` lacks: embedded pictures a rewrite
   removes or replaces.
6. **chorus ids in files:** yes, `CHORUS_RECORDING_ID` is written, so moves done outside chorus
   are followed by id; G-195's content match stays as the fallback for files without one.
7. **Moves between library directories:** allowed.
8. **Playlist files:** imported playlist files are a one-time import and chorus never writes them
   afterwards. Only chorus's own exported playlists are regenerated after a move.
9. **Who may apply:** `curate`.
10. **Order of work:** after smart playlists, as recommended.

## Open questions as asked (recommended default first)
1. **What should the library look like on disk in a year?** One tree by artist whatever the
   source (`{filed_under}/[{year}] {album}/…`, with the source only in the database as
   provenance), or the source trees kept (`Spotify/`, `YTMusic/`, `CDs/`…)? *Default: the
   measured template above for the two downloader trees, everything else kept, until the owner
   picks the target layout; `OSTs/` moves under composers only when he says so.* An open-ended
   one: which folder do you open most by hand today, and why that one?
2. **The YouTube Music tree's 77 inconsistencies** (padding, `_` for `:`, "&"/"and"): *Default:
   normalise them with the first apply (they are what the reorganiser is for), shown in the
   preview.* Alternative: a `keep` rule for that tree until its tags are fixed.
3. **ID3v2 version for MP3s:** *Default: keep each file's version (2.4 stays 2.4, 2.3 stays 2.3),
   new tags as 2.4 (Picard's default).* Alternatives: always 2.4 (Picard upgrades); always 2.3
   (oldest players).
4. **Sanitiser:** *Default `posix`* (answered: `portable`) (reproduces the layout; 119 paths hold `:` or `?*<>|"\`).
   Alternative `portable`, needed if the library is ever copied to FAT/exFAT or Windows.
5. **Backups:** *Default `tags`* (tag blocks and removed pictures beside the database, small).
   Alternatives: `file` (a capped full copy of every rewritten file), `none`.
6. **chorus ids in files** (`CHORUS_RECORDING_ID`): *Default no*; outside moves are recognised by
   content [G-195]. Yes would make outside moves trivial to follow, at the cost of a chorus-only
   tag in every file.
7. **Moves between library directories** (a rule with `into "<directory>"`): *Default: allowed,
   cross-device path as above.* Alternative: templates stay inside the file's directory.
8. **Imported playlist files that name a moved song:** *Default: rewrite those lines, journaled
   and undoable, when playlist writes are on.* Alternative: never touch files chorus didn't write,
   and warn.
9. **Who may apply:** *Default `curate`* (admins hold it and can grant it). Alternative: admin
   only for moves, `curate` for tag writes.
10. **Order of work:** *Default: G-196 now (small); the tag writer and the reorganiser as the first
    M5 slices, after the current order (debt → shuffle → offline → sort → history → smart
    playlists).* Alternative: pull them before offline downloads, since the owner wants the
    library normalised before devices download it.

_Written in session-013 — 2026-12-11 (design: the tag writer, renamer and reorganiser, the default template measured on the owner's library, the playlist write toggle)._
